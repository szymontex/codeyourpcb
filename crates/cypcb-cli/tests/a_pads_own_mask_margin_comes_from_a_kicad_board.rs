//! A pad's own mask opening is read from a KiCad board, not only from a footprint.
//!
//! `cargo test -p cypcb-cli --test a_pads_own_mask_margin_comes_from_a_kicad_board`
//!
//! The reader took `(solder_mask_margin ...)` from a `.kicad_mod` and dropped
//! it from a footprint inside a `.kicad_pcb`: the pad parser read it and the
//! footprint built from the pads left it out. Measured 2026-12-23 on a probe
//! with one pad asking for 0.3mm: the board exported the board's opening, and
//! `from-kicad` wrote no `mask`. 278 pads on 18 of KiCad's test boards state
//! one.

use std::path::Path;
use std::process::Command;

/// Two 1mm round pads on one part, one asking for 0.3mm of opening and one
/// asking for nothing, and a part on the bottom with a pad asking for 0.2mm.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user))
  (net 0 "")
  (footprint "TWO" (layer "F.Cu") (at 10 10)
    (property "Reference" "J1")
    (pad "1" smd circle (at -2 0) (size 1 1) (layers "F.Cu" "F.Mask") (solder_mask_margin 0.3))
    (pad "2" smd circle (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask")))
  (footprint "ONE" (layer "B.Cu") (at 20 10)
    (property "Reference" "J2")
    (pad "1" smd circle (at 1 0.5) (size 1 1) (layers "B.Cu" "B.Mask") (solder_mask_margin 0.2)))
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

fn exported(who: &str) -> cypcb_fixtures::ScratchDir {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-kicad-mask-margin-{who}"));
    std::fs::write(dir.join("mm.kicad_pcb"), BOARD).expect("the fixture is writable");
    dir
}

#[test]
fn the_board_opens_the_mask_as_far_as_each_pad_asks() {
    let dir = exported("board");
    run(&dir, &["export", "mm.kicad_pcb", "-o", "board"]);
    // 1mm of copper: 0.3mm each side is 1.6mm, the board's 0.05mm is 1.1mm.
    assert_eq!(
        circles(&read(&dir.join("board/gerber/mm-F_Mask.gbr"))),
        ["1.100000", "1.600000"]
    );
    // On the bottom too: 0.2mm each side is 1.4mm.
    assert_eq!(
        circles(&read(&dir.join("board/gerber/mm-B_Mask.gbr"))),
        ["1.400000"]
    );
}

#[test]
fn from_kicad_writes_the_opening_a_pad_asks_for() {
    let dir = exported("design");
    run(&dir, &["from-kicad", "mm.kicad_pcb", "-o", "mm.cypcb"]);
    run(&dir, &["export", "mm.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "mm.cypcb", "-o", "design"]);
    let design = read(&dir.join("mm.cypcb"));
    assert!(design.contains("mask 0.300000mm"), "{design}");
    assert!(design.contains("mask 0.200000mm"), "{design}");
    for file in ["gerber/mm-F_Mask.gbr", "gerber/mm-B_Mask.gbr"] {
        let strip = |text: String| {
            text.lines()
                .filter(|line| !line.starts_with("G04 Board:"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(
            strip(read(&dir.join("board").join(file))),
            strip(read(&dir.join("design").join(file))),
            "{file}"
        );
    }
}

/// A mounting hole on `*.Mask` alone, asking for 1.2mm, and the same hole
/// asking for nothing - the way KiCad's mounting-hole footprints are written.
const HOLES: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user))
  (net 0 "")
  (footprint "HOLE" (layer "F.Cu") (at 5 5)
    (property "Reference" "H1")
    (pad "" np_thru_hole circle (at 0 0) (size 5 5) (drill 2.7) (layers "*.Mask") (solder_mask_margin 1.2)))
  (footprint "HOLE_PLAIN" (layer "F.Cu") (at 15 5)
    (property "Reference" "H2")
    (pad "" np_thru_hole circle (at 0 0) (size 4 4) (drill 2.7) (layers "*.Mask")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#;

#[test]
fn a_hole_with_no_copper_is_not_grown_by_its_own_margin() {
    // A margin keeps the mask off copper, and a hole on `*.Mask` alone has
    // none: kicad-cli 10.0.6 opens these two at 5mm and 4mm, measured
    // 2026-12-23. The reader cannot yet tell such a hole from one listed on
    // `*.Cu` too, which KiCad grows, so both holes keep the board's figure
    // and the 1.2mm the first asks for grows neither.
    let dir = cypcb_fixtures::scratch_dir("cypcb-kicad-mask-margin-holes");
    std::fs::write(dir.join("mm.kicad_pcb"), HOLES).expect("the fixture is writable");
    run(&dir, &["export", "mm.kicad_pcb", "-o", "board"]);
    for side in ["F_Mask", "B_Mask"] {
        assert_eq!(
            circles(&read(&dir.join(format!("board/gerber/mm-{side}.gbr")))),
            ["4.100000", "5.100000"],
            "{side}"
        );
    }
}
