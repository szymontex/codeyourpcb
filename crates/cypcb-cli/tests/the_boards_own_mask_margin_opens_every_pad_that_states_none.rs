//! A board's own mask margin opens every pad that states none.
//!
//! `cargo test -p cypcb-cli --test the_boards_own_mask_margin_opens_every_pad_that_states_none`
//!
//! A KiCad board says how far its mask opens past every pad that states no
//! margin of its own: `(setup (pad_to_mask_clearance 0))`. 123 of KiCad's 132
//! test boards say it and 110 of those say 0. The reader dropped it, so every
//! such pad was opened by the fabricator table's 0.05 mm instead. Measured on
//! this board with `kicad-cli` 10.0.6: with 0 the 1 mm pad opens at 1.0 mm
//! and the 1.6 mm drilled pad at 1.6 mm, with 0.1 at 1.2 mm and 1.8 mm, and
//! the pad that asks for 0.3 mm opens at 1.6 mm with either.

use std::path::Path;
use std::process::Command;

/// Two 1 mm round pads on one part, one asking for 0.3 mm of opening and one
/// asking for nothing, and a drilled pad 1.6 mm across asking for nothing.
fn board(margin: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user))
  (setup (pad_to_mask_clearance {margin}))
  (net 0 "")
  (footprint "TWO" (layer "F.Cu") (at 10 10)
    (property "Reference" "J1")
    (pad "1" smd circle (at -2 0) (size 1 1) (layers "F.Cu" "F.Mask") (solder_mask_margin 0.3))
    (pad "2" smd circle (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask"))
    (pad "3" thru_hole circle (at 0 3) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#
    )
}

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

fn scratch(who: &str, margin: &str) -> cypcb_fixtures::ScratchDir {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-board-mask-margin-{who}"));
    std::fs::write(dir.join("mm.kicad_pcb"), board(margin)).expect("the fixture is writable");
    dir
}

#[test]
fn the_board_opens_each_pad_as_kicad_does() {
    for (margin, top, bottom) in [
        ("0", vec!["1.000000", "1.600000"], vec!["1.600000"]),
        (
            "0.1",
            vec!["1.200000", "1.600000", "1.800000"],
            vec!["1.800000"],
        ),
    ] {
        let dir = scratch(&format!("board-{margin}"), margin);
        run(&dir, &["export", "mm.kicad_pcb", "-o", "board"]);
        assert_eq!(
            circles(&read(&dir.join("board/gerber/mm-F_Mask.gbr"))),
            top,
            "pad_to_mask_clearance {margin}, top"
        );
        assert_eq!(
            circles(&read(&dir.join("board/gerber/mm-B_Mask.gbr"))),
            bottom,
            "pad_to_mask_clearance {margin}, bottom"
        );
    }
}

#[test]
fn from_kicad_writes_the_margin_and_the_design_exports_the_same_masks() {
    let dir = scratch("design", "0.1");
    run(&dir, &["from-kicad", "mm.kicad_pcb", "-o", "mm.cypcb"]);
    run(&dir, &["export", "mm.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "mm.cypcb", "-o", "design"]);
    let design = read(&dir.join("mm.cypcb"));
    let block = &design[design.find("board ").expect("a board block")..];
    let block = &block[..block.find('}').expect("the block closes")];
    assert!(block.contains("mask 0.100000mm"), "{design}");
    let strip = |text: String| {
        text.lines()
            .filter(|line| !line.starts_with("G04 Board:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    for file in ["gerber/mm-F_Mask.gbr", "gerber/mm-B_Mask.gbr"] {
        assert_eq!(
            strip(read(&dir.join("board").join(file))),
            strip(read(&dir.join("design").join(file))),
            "{file}"
        );
    }
}

#[test]
fn to_kicad_writes_the_boards_margin_over_the_houses() {
    let dir = scratch("back", "0");
    run(&dir, &["from-kicad", "mm.kicad_pcb", "-o", "mm.cypcb"]);
    run(
        &dir,
        &[
            "to-kicad",
            "mm.cypcb",
            "-o",
            "back.kicad_pcb",
            "--preset",
            "pcbway",
        ],
    );
    let back = read(&dir.join("back.kicad_pcb"));
    assert!(back.contains("(pad_to_mask_clearance 0)"), "{back}");
    assert!(!back.contains("(pad_to_mask_clearance 0.0508)"), "{back}");
    run(&dir, &["from-kicad", "back.kicad_pcb", "-o", "again.cypcb"]);
    let again = read(&dir.join("again.cypcb"));
    assert!(again.contains("    mask 0.000000mm"), "{again}");
}

/// Two 1 mm square pads 0.18 mm apart, on a board that asks for `margin`.
fn bridge_board(margin: Option<&str>) -> String {
    let setup = margin.map_or(String::new(), |m| {
        format!("  (setup (pad_to_mask_clearance {m}))\n")
    });
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user))
{setup}  (net 0 "")
  (footprint "TWO" (layer "F.Cu") (at 10 10)
    (property "Reference" "J1")
    (pad "1" smd rect (at -0.59 0) (size 1 1) (layers "F.Cu" "F.Mask"))
    (pad "2" smd rect (at 0.59 0) (size 1 1) (layers "F.Cu" "F.Mask")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#
    )
}

fn check(dir: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["check", "b.kicad_pcb"])
        .current_dir(dir)
        .output()
        .expect("the binary runs");
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
}

#[test]
fn check_measures_the_mask_bridge_with_the_boards_margin() {
    // The house opens 0.05 mm each side and leaves 0.08 mm of mask between
    // the two, under its 0.1 mm; the board's 0 leaves all 0.18 mm.
    for (who, margin, bridge) in [("house", None, true), ("board", Some("0"), false)] {
        let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-board-mask-bridge-{who}"));
        std::fs::write(dir.join("b.kicad_pcb"), bridge_board(margin)).expect("writable");
        let said = check(&dir);
        assert_eq!(said.contains("solder-mask-bridge"), bridge, "{who}: {said}");
    }
}

#[test]
fn a_design_states_the_margin_in_its_board_block() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-board-mask-margin-language");
    std::fs::write(
        dir.join("d.cypcb"),
        "version 1\n\nboard d {\n    size 20mm x 20mm\n    layers 2\n    mask 0.1mm\n}\n\ncomponent R1 resistor \"0805\" {\n    at 10mm, 10mm\n}\n",
    )
    .expect("writable");
    run(&dir, &["export", "d.cypcb", "-o", "out"]);
    let with = read(&dir.join("out/gerber/d-F_Mask.gbr"));
    std::fs::write(
        dir.join("d.cypcb"),
        "version 1\n\nboard d {\n    size 20mm x 20mm\n    layers 2\n}\n\ncomponent R1 resistor \"0805\" {\n    at 10mm, 10mm\n}\n",
    )
    .expect("writable");
    run(&dir, &["export", "d.cypcb", "-o", "plain"]);
    let without = read(&dir.join("plain/gerber/d-F_Mask.gbr"));
    assert_ne!(
        with, without,
        "the board's 0.1 mm is not the house's 0.05 mm"
    );

    std::fs::write(
        dir.join("bad.cypcb"),
        "version 1\n\nboard d {\n    size 20mm x 20mm\n    mask\n}\n",
    )
    .expect("writable");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["check", "bad.cypcb"])
        .current_dir(&dir)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        !output.status.success(),
        "a margin with no number is refused: {said}"
    );
}
