//! A custom pad read from KiCad keeps the copper drawn on it through a save.
//!
//! `cargo test -p cypcb-cli --test the_language_carries_the_copper_drawn_on_a_pad`
//!
//! The language had no words for copper drawn on a pad, so `from-kicad` wrote
//! a custom pad as its anchor alone. Measured 2026-12-23 on a probe board with
//! a 0.3mm anchor and a 3 by 0.4mm bar: the design it wrote said `pad 1 rect
//! ... size 0.3mm x 0.3mm` and nothing else, and said nothing about dropping
//! the bar either. A pad now carries a block of `fill`, `line` and `dot`, and
//! the files exported from the design are the files exported from the board.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("the crate sits two levels below the repo root")
        .to_path_buf()
}

/// A part turned 30 degrees, its custom pad off its middle and turned 20 more,
/// with one piece of each kind drawn on it.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (35 "F.Paste" user))
  (net 0 "") (net 1 "A")
  (footprint "JUMPER" (layer "F.Cu") (at 10 10 30)
    (property "Reference" "U1")
    (pad "1" smd custom (at 1 0.5 50) (size 0.3 0.3) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "A")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.2) (xy 3 -0.2) (xy 3 0.2) (xy 0 0.2)) (width 0) (fill yes))
        (gr_line (start 0 0) (end 0 2) (width 0.2))
        (gr_circle (center -1 0) (end -0.75 0) (width 0) (fill yes)))))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#;

fn run(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {said}");
    said
}

/// A gerber without the line naming the board, which the two names differ in.
fn copper(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .filter(|line| !line.starts_with("G04 Board:"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn saved(who: &str) -> (cypcb_fixtures::ScratchDir, String) {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-drawn-language-{who}"));
    std::fs::write(dir.join("jp.kicad_pcb"), BOARD).expect("the fixture is writable");
    let _ = repo_root();
    run(&dir, &["from-kicad", "jp.kicad_pcb", "-o", "jp.cypcb"]);
    let design = std::fs::read_to_string(dir.join("jp.cypcb")).expect("the design was written");
    (dir, design)
}

#[test]
fn from_kicad_writes_the_copper_drawn_on_a_custom_pad() {
    let (_, design) = saved("writes");
    for word in [
        "fill 0.000000mm, 0.200000mm to 3.000000mm, 0.200000mm to 3.000000mm, -0.200000mm to 0.000000mm, -0.200000mm",
        "line 0.000000mm, 0.000000mm to 0.000000mm, -2.000000mm width 0.200000mm",
        "dot -1.000000mm, 0.000000mm radius 0.250000mm",
    ] {
        assert!(design.contains(word), "{word} is missing from:\n{design}");
    }
}

#[test]
fn the_design_exports_the_copper_the_board_does() {
    let (dir, _) = saved("exports");
    run(&dir, &["export", "jp.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "jp.cypcb", "-o", "design"]);
    for layer in ["F_Cu", "F_Mask", "F_Paste"] {
        let board = copper(&dir.join("board/gerber").join(format!("jp-{layer}.gbr")));
        let design = copper(&dir.join("design/gerber").join(format!("jp-{layer}.gbr")));
        assert_eq!(board, design, "{layer}");
    }
}

#[test]
fn a_saved_design_reads_back_to_the_same_design() {
    let (dir, design) = saved("again");
    run(&dir, &["export", "jp.cypcb", "-o", "first"]);
    // Read the design and write it out a second time: the block comes back
    // as it went.
    run(&dir, &["to-kicad", "jp.cypcb", "-o", "again.kicad_pcb"]);
    run(
        &dir,
        &["from-kicad", "again.kicad_pcb", "-o", "again.cypcb"],
    );
    let again = std::fs::read_to_string(dir.join("again.cypcb")).expect("written");
    let blocks = |text: &str| -> Vec<String> {
        text.lines()
            .map(str::trim)
            .filter(|line| {
                line.starts_with("fill ") || line.starts_with("line ") || line.starts_with("dot ")
            })
            .map(str::to_string)
            .collect()
    };
    assert_eq!(blocks(&design).len(), 3, "{design}");
    assert_eq!(blocks(&design), blocks(&again), "{again}");
}
