//! A pad of a KiCad board that states its own clearance is held to it.
//!
//! `cargo test -p cypcb-cli --test a_pad_states_its_own_clearance`
//!
//! KiCad writes `(clearance C)` inside a pad, or inside a footprint for every
//! pad of it that states none, and the figure stands in for what the pad's
//! net asks: "a blank pad clearance will cause the pad clearance to be
//! inherited from any clearance override set on the footprint, or the
//! board's design rules and netclass rules if the footprint clearance is also
//! empty" (KiCad 9 manual, pad properties). Two pieces of copper keep the
//! larger of what each asks.
//!
//! Until 2026-12-22 the reader dropped the figure, and `check` held every such
//! pad to its net. 12 of the 132 KiCad boards it is compared on state one on a
//! footprint, 16 on 69 pads.
//!
//! The board: `U1` at 10,10 with two pads 1mm square, pad 1 at 8,10 on `A`
//! and pad 2 at 12,10 on `B`. A track 0.2mm wide on `T` runs level with them,
//! 0.2mm of board between its copper and the top side of pad 1 unless a test
//! moves it. The board states no net class, so its floor is 0.127mm.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The board, with what the footprint and its first pad say of their
/// clearance, and the track's centre line `y`.
fn board(footprint: &str, pad: &str, y: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B") (net 3 "T")
  (footprint "PAIR" (layer "F.Cu") (at 10 10) {footprint}
    (property "Reference" "U1")
    (pad "1" smd rect (at -2 0) (size 1 1) (layers "F.Cu") (net 1 "A") {pad})
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (net 2 "B")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts"))
  (segment (start 5 {y}) (end 10 {y}) (width 0.2) (layer "F.Cu") (net 3))
)
"#
    )
}

/// 0.2mm of board between the track's copper and pad 1.
const NEAR: &str = "10.8";

fn check(name: &str, source: &str) -> String {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-own-clearance-{name}"));
    let path: PathBuf = dir.join("board.kicad_pcb");
    std::fs::write(&path, source).expect("the fixture is writable");
    check_path(&path)
}

/// What `check` says of a board on disk.
fn check_path(path: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .arg("check")
        .arg(path)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    // A board that does not read is checked for nothing, and every test here
    // that asks for no row would pass on it.
    assert!(
        !said.contains("cypcb::"),
        "the fixture has to read without an error:\n{said}"
    );
    said
}

fn rows_at_u1(said: &str) -> Vec<&str> {
    said.lines()
        .filter(|line| line.contains("U1") && line.contains("Clearance violation"))
        .collect()
}

#[test]
fn a_pad_that_states_nothing_is_held_to_the_floor() {
    let said = check("quiet", &board("", "", NEAR));
    assert!(
        rows_at_u1(&said).is_empty(),
        "0.2mm clears the 0.127mm floor:\n{said}"
    );
}

#[test]
fn a_pad_that_states_its_own_figure_is_held_to_it() {
    let said = check("pad", &board("", "(clearance 0.5)", NEAR));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(
        rows[0].contains("0.20mm actual, 0.50mm required"),
        "the row names what the pad asks:\n{said}"
    );
}

#[test]
fn a_footprint_figure_holds_each_pad_that_states_none() {
    let said = check("footprint", &board("(clearance 0.5)", "", NEAR));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("0.20mm actual, 0.50mm required"), "{said}");
}

#[test]
fn a_pad_figure_goes_before_its_footprint() {
    // The footprint asks 0.5mm and pad 1 asks 0.15mm for itself: 0.2mm clears
    // pad 1. Pad 2 still takes the footprint's figure, and the track ends
    // 1.5mm from it.
    let said = check(
        "pad-first",
        &board("(clearance 0.5)", "(clearance 0.15)", NEAR),
    );
    assert!(rows_at_u1(&said).is_empty(), "{said}");
}

#[test]
fn a_figure_wider_than_any_net_asks_is_looked_for_as_far_as_it_reaches() {
    // 0.8mm of board, and the pad asks 1mm: further than the floor reaches,
    // so the pair has to be looked for from as far as the pad asks.
    let said = check("far", &board("", "(clearance 1)", "11.4"));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("0.80mm actual, 1.00mm required"), "{said}");
}

#[test]
fn a_pad_figure_under_the_floor_does_not_lower_it() {
    // 0.1mm of board; the pad asks 0.05mm, and the board's floor is 0.127mm.
    let said = check("under-floor", &board("", "(clearance 0.05)", "10.7"));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("0.10mm actual, 0.13mm required"), "{said}");
}

#[test]
fn two_pads_under_the_floor_are_held_to_it() {
    // `U2`'s pad sits 0.1mm above pad 1 of `U1`, both ask 0.05mm, and the
    // track is far off: the floor is what holds the pair.
    let u2 = r#"  (footprint "DOT" (layer "F.Cu") (at 8 11.1)
    (property "Reference" "U2")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 4 "C") (clearance 0.05)))
"#;
    let source = board("", "(clearance 0.05)", "18")
        .replace("(net 3 \"T\")", "(net 3 \"T\") (net 4 \"C\")")
        .replace("  (gr_rect", &format!("{u2}  (gr_rect"));
    let said = check("two-under-floor", &source);
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("U2"), "{said}");
    assert!(rows[0].contains("0.10mm actual, 0.13mm required"), "{said}");
}

/// Runs `cypcb <command> <input> -o <output>` and returns what it wrote.
fn convert(command: &str, input: &Path, output: &Path) -> String {
    let run = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .arg(command)
        .arg(input)
        .arg("-o")
        .arg(output)
        .output()
        .expect("the binary runs");
    assert!(
        run.status.success(),
        "{command}: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    std::fs::read_to_string(output).expect("the file was written")
}

#[test]
fn each_pad_is_saved_with_the_figure_it_ends_up_with() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-own-clearance-saved");
    let kicad = dir.join("board.kicad_pcb");
    std::fs::write(&kicad, board("(clearance 0.5)", "(clearance 0.15)", NEAR))
        .expect("the fixture is writable");
    let saved = convert("from-kicad", &kicad, &dir.join("board.cypcb"));
    let pad = |number: &str| {
        saved
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("pad {number} ")))
            .unwrap_or_else(|| panic!("no pad {number}:\n{saved}"))
    };
    assert!(pad("1").contains("clearance 0.15"), "pad 1's own:\n{saved}");
    assert!(
        pad("2").contains("clearance 0.5"),
        "pad 2's, from its footprint:\n{saved}"
    );
}

#[test]
fn a_saved_design_is_checked_by_its_figures_and_written_back_with_them() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-own-clearance-round-trip");
    let kicad = dir.join("board.kicad_pcb");
    std::fs::write(&kicad, board("", "(clearance 0.5)", NEAR)).expect("the fixture is writable");
    let design = dir.join("board.cypcb");
    let saved = convert("from-kicad", &kicad, &design);

    let said = check_path(&design);
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{saved}\n{said}");
    assert!(rows[0].contains("0.20mm actual, 0.50mm required"), "{said}");

    let written = convert("to-kicad", &design, &dir.join("back.kicad_pcb"));
    assert_eq!(written.matches("(clearance 0.5)").count(), 1, "{written}");
}

#[test]
fn a_part_on_the_bottom_keeps_the_figures_of_its_pads() {
    // A design places a bottom part by flipping its footprint over once, and
    // the flip has to carry what each pad asks of other copper. The part, its
    // pads and the track all sit on B.Cu; the track runs 0.2mm of board from
    // both pads, which ask 0.5mm by their footprint.
    let dir = cypcb_fixtures::scratch_dir("cypcb-own-clearance-bottom");
    let kicad = dir.join("board.kicad_pcb");
    let source = board("(clearance 0.5)", "", NEAR)
        .replace(
            r#"(footprint "PAIR" (layer "F.Cu")"#,
            r#"(footprint "PAIR" (layer "B.Cu")"#,
        )
        .replace(r#"(layers "F.Cu")"#, r#"(layers "B.Cu")"#)
        .replace(
            "(start 5 10.8) (end 10 10.8) (width 0.2) (layer \"F.Cu\")",
            "(start 5 10.8) (end 15 10.8) (width 0.2) (layer \"B.Cu\")",
        );
    assert_eq!(source.matches("B.Cu").count(), 5, "{source}");
    std::fs::write(&kicad, source).expect("the fixture is writable");
    let design = dir.join("board.cypcb");
    let saved = convert("from-kicad", &kicad, &design);
    assert!(
        saved.contains("bottom"),
        "the part is saved on the bottom:\n{saved}"
    );

    let said = check_path(&design);
    // One row is listed per contact, so the two pads come as one row and the
    // count of clearance rows behind it.
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{saved}\n{said}");
    assert!(rows[0].contains("0.20mm actual, 0.50mm required"), "{said}");
    assert!(said.contains("clearance: 2"), "{said}");
}
