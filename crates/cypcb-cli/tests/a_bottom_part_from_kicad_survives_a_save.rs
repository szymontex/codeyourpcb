//! A part on the bottom read from KiCad is where it was after a save.
//!
//! `cargo test -p cypcb-cli --test a_bottom_part_from_kicad_survives_a_save`
//!
//! KiCad stores a bottom part's pads where they land, already turned over,
//! and the reader places them as they are. `from-kicad` wrote that footprint
//! beside `side bottom`, and reading the design turned it over a second time.
//! Measured 2026-12-23 on a probe, a bottom part at (20, 10) with a pad at
//! (1, 0.5): the board exported the pad at x 21, as `kicad-cli` does, and the
//! saved design at x 19. On KiCad's test boards that is 846 parts on 38 boards.
//! The writer now sets such a footprint upright, and gives it a name of its
//! own when a part on the top wears the stored one.

use std::path::Path;
use std::process::Command;

/// A part on each face wearing one footprint, as KiCad shares it when the
/// stored pads agree, and a turned part on the bottom with a slot, a mask
/// opening of its own and a pad off its middle turned in it.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user) (35 "F.Paste" user) (34 "B.Paste" user))
  (net 0 "") (net 1 "A")
  (footprint "HDR" (layer "F.Cu") (at 5 5)
    (property "Reference" "J1")
    (pad "1" thru_hole rect (at -1.27 0) (size 1.7 1.7) (drill 1) (layers "*.Cu" "*.Mask"))
    (pad "2" thru_hole circle (at 1.27 0) (size 1.7 1.7) (drill 1) (layers "*.Cu" "*.Mask")))
  (footprint "HDR" (layer "B.Cu") (at 5 15)
    (property "Reference" "J2")
    (pad "1" thru_hole rect (at -1.27 0) (size 1.7 1.7) (drill 1) (layers "*.Cu" "*.Mask"))
    (pad "2" thru_hole circle (at 1.27 0) (size 1.7 1.7) (drill 1) (layers "*.Cu" "*.Mask")))
  (footprint "PART" (layer "B.Cu") (at 20 10 30)
    (property "Reference" "U2")
    (pad "1" smd rect (at 1 0.5 50) (size 0.6 0.3) (layers "B.Cu" "B.Paste" "B.Mask") (solder_mask_margin 0.1) (net 1 "A"))
    (pad "2" thru_hole oval (at -2 0 30) (size 2.4 1.4) (drill oval 1.6 0.8) (layers "*.Cu" "*.Mask")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#;

fn run(dir: &Path, args: &[&str]) {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .expect("the binary runs");
    assert!(
        output.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A file without the lines that name the board, which the two names differ in.
fn read(path: &Path) -> String {
    std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .filter(|line| !line.starts_with("G04 Board:") && !line.starts_with(';'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_saved_design_exports_the_files_the_board_does() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-bottom-from-kicad");
    std::fs::write(dir.join("jp.kicad_pcb"), BOARD).expect("the fixture is writable");
    run(&dir, &["from-kicad", "jp.kicad_pcb", "-o", "jp.cypcb"]);
    run(&dir, &["export", "jp.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "jp.cypcb", "-o", "design"]);
    for file in [
        "gerber/jp-B_Cu.gbr",
        "gerber/jp-B_Mask.gbr",
        "gerber/jp-B_Paste.gbr",
        "gerber/jp-F_Cu.gbr",
        "gerber/jp-F_Mask.gbr",
        "drill/jp-PTH.drl",
    ] {
        assert_eq!(
            read(&dir.join("board").join(file)),
            read(&dir.join("design").join(file)),
            "{file}"
        );
    }
}

#[test]
fn the_upright_footprint_is_written_under_a_name_a_designer_would_write() {
    // The writer files the upright copy under a key of its own; the design
    // names it as the board did, or beside it when a part on the top wears
    // the stored one.
    let dir = cypcb_fixtures::scratch_dir("cypcb-bottom-from-kicad-names");
    std::fs::write(dir.join("jp.kicad_pcb"), BOARD).expect("the fixture is writable");
    run(&dir, &["from-kicad", "jp.kicad_pcb", "-o", "jp.cypcb"]);
    let design = std::fs::read_to_string(dir.join("jp.cypcb")).expect("the design was written");
    for line in ["footprint HDR {", "footprint HDR_2 {", "footprint PART {"] {
        assert!(design.contains(line), "{line} is missing from:\n{design}");
    }
    assert!(!design.contains("as-placed"), "{design}");
}
