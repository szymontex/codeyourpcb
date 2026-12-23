//! A part's own mask margin opens each of its pads that states none.
//!
//! `cargo test -p cypcb-cli --test a_parts_own_mask_margin_opens_each_of_its_pads_that_states_none`
//!
//! A KiCad footprint can say how far the mask opens past those of its pads
//! that state no margin of their own: `(footprint ... (solder_mask_margin
//! 0.05))`. The pad's own figure wins over it and it wins over the board's.
//! 92 footprints on 4 of the 132 test boards say it, and the reader dropped
//! it, so their pads opened by the board's figure: 146 openings on one board
//! came out 0.1 mm narrower than `kicad-cli` makes them. Measured on this
//! board with `kicad-cli` 10.0.6: top 1.6 mm (the pad's own 0.3), 1.2 mm and
//! 1.8 mm (the part's 0.1 on a 1 mm and a 1.6 mm pad), 1.0 mm (the other
//! part, the board's 0); bottom 1.8 mm.

use std::path::Path;
use std::process::Command;

/// A part asking for 0.1 mm with a pad asking for 0.3 mm, a pad asking for
/// nothing and a drilled pad asking for nothing, and a part asking for
/// nothing, on a board that asks for 0.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "TWO" (layer "F.Cu") (at 10 10)
    (solder_mask_margin 0.1)
    (property "Reference" "J1")
    (pad "1" smd circle (at -2 0) (size 1 1) (layers "F.Cu" "F.Mask") (solder_mask_margin 0.3))
    (pad "2" smd circle (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask"))
    (pad "3" thru_hole circle (at 0 3) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask")))
  (footprint "ONE" (layer "F.Cu") (at 20 10)
    (property "Reference" "J2")
    (pad "1" smd circle (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask")))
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

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The circle apertures a gerber defines, as their diameters.
fn circles(gerber: &str) -> Vec<String> {
    let mut out: Vec<String> = gerber
        .lines()
        .filter_map(|line| line.strip_prefix("%ADD"))
        .filter_map(|rest| {
            rest.split_once("C,")
                .map(|(_, size)| size.trim_end_matches("*%").to_string())
        })
        .collect();
    out.sort();
    out
}

fn scratch(who: &str) -> cypcb_fixtures::ScratchDir {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-part-mask-margin-{who}"));
    std::fs::write(dir.join("fm.kicad_pcb"), BOARD).expect("the fixture is writable");
    dir
}

#[test]
fn the_part_opens_its_pads_as_kicad_does() {
    let dir = scratch("export");
    run(&dir, &["export", "fm.kicad_pcb", "-o", "board"]);
    assert_eq!(
        circles(&read(&dir.join("board/gerber/fm-F_Mask.gbr"))),
        ["1.000000", "1.200000", "1.600000", "1.800000"]
    );
    assert_eq!(
        circles(&read(&dir.join("board/gerber/fm-B_Mask.gbr"))),
        ["1.800000"]
    );
}

#[test]
fn the_design_from_kicad_opens_the_same_masks() {
    let dir = scratch("design");
    run(&dir, &["from-kicad", "fm.kicad_pcb", "-o", "fm.cypcb"]);
    run(&dir, &["export", "fm.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "fm.cypcb", "-o", "design"]);
    let strip = |text: String| {
        text.lines()
            .filter(|line| !line.starts_with("G04 Board:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    for file in ["gerber/fm-F_Mask.gbr", "gerber/fm-B_Mask.gbr"] {
        assert_eq!(
            strip(read(&dir.join("board").join(file))),
            strip(read(&dir.join("design").join(file))),
            "{file}"
        );
    }
}

/// `to-kicad` wrote no pad's own margin, so a pad asking for 0.3 mm came back
/// opened by the board's figure.
#[test]
fn to_kicad_and_back_keeps_every_opening() {
    let dir = scratch("back");
    run(&dir, &["from-kicad", "fm.kicad_pcb", "-o", "fm.cypcb"]);
    run(&dir, &["to-kicad", "fm.cypcb", "-o", "back.kicad_pcb"]);
    let back = read(&dir.join("back.kicad_pcb"));
    assert!(back.contains("(solder_mask_margin 0.3)"), "{back}");
    run(&dir, &["export", "back.kicad_pcb", "-o", "again"]);
    assert_eq!(
        circles(&read(&dir.join("again/gerber/back-F_Mask.gbr"))),
        ["1.000000", "1.200000", "1.600000", "1.800000"]
    );
}
