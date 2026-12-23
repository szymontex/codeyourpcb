//! `check` measures words in copper against the copper of every net.
//!
//! `cargo test -p cypcb-cli --test check_sees_words_in_copper`
//!
//! A word etched into a copper layer is copper of no net. The pour kept clear
//! of it, and `check` did not see it: a track of a net drawn through a word,
//! which joins the word to the net and shorts any two nets it touches, passed.

use std::path::Path;
use std::process::Command;

/// `TOP` on the top copper, 2 mm tall in 0.3 mm strokes: its box runs from
/// x 7.78 to 12.22 and from sheet y 7 to 9. A track of `A` runs through it, a
/// track of `B` 0.2 mm wide passes 0.05 mm over it, a pad of `B` stands
/// 0.10 mm under its `O`, a via of `A` 0.08 mm right of its `P`. Two more
/// tracks cross it and are not measured: one on the bottom, one on no net.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start 0 0) (end 40 30) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
  (gr_text "TOP" (at 10 8) (layer "F.Cu") (effects (font (size 2 2) (thickness 0.3))))
  (segment (start 5 8) (end 15 8) (width 0.25) (layer "F.Cu") (net 1))
  (segment (start 5 8.2) (end 15 8.2) (width 0.25) (layer "B.Cu") (net 2))
  (segment (start 8 6.7) (end 12 6.7) (width 0.2) (layer "F.Cu") (net 2))
  (segment (start 5 7.6) (end 11 7.6) (width 0.25) (layer "F.Cu") (net 0))
  (footprint "P" (layer "F.Cu") (at 10 9.75)
    (property "Reference" "P1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "B")))
  (via (at 12.75 7.5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1))
)
"#;

/// What `check` says, and whether it passed.
fn check(dir: &Path, file: &str) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["check", file])
        .current_dir(dir)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.success(), said)
}

fn run(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {said}");
    said
}

/// Each row about the word, from its pair onwards.
fn word_rows(said: &str) -> Vec<String> {
    let mut rows: Vec<String> = said
        .lines()
        .filter_map(|line| line.find("word 'TOP'").map(|at| line[at..].to_string()))
        .collect();
    rows.sort();
    rows
}

fn board(who: &str, text: &str) -> cypcb_fixtures::ScratchDir {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-check-words-{who}"));
    std::fs::write(dir.join("w.kicad_pcb"), text).expect("the fixture is writable");
    dir
}

#[test]
fn a_track_through_a_word_and_copper_too_near_it_are_rows() {
    let dir = board("rows", BOARD);
    let (passed, said) = check(&dir, "w.kicad_pcb");
    assert!(!passed, "{said}");
    assert_eq!(
        word_rows(&said),
        [
            "word 'TOP' ↔ P1: Clearance violation: 0.10mm actual, 0.13mm required",
            "word 'TOP' ↔ trace 'A': Clearance violation: 0.00mm actual, 0.13mm required",
            "word 'TOP' ↔ trace 'B': Clearance violation: 0.05mm actual, 0.13mm required",
            "word 'TOP' ↔ via 'A': Clearance violation: 0.08mm actual, 0.13mm required",
        ],
        "{said}"
    );
    assert!(said.contains("4 DRC violation(s)"), "{said}");
}

#[test]
fn a_word_clear_of_copper_passes() {
    let dir = board(
        "clear",
        &BOARD.replace("(at 10 8) (layer \"F.Cu\")", "(at 30 20) (layer \"F.Cu\")"),
    );
    let (passed, said) = check(&dir, "w.kicad_pcb");
    assert!(passed, "{said}");
    assert!(word_rows(&said).is_empty(), "{said}");
}

#[test]
fn a_word_on_the_other_face_is_not_measured_against_this_one() {
    let dir = board(
        "face",
        &BOARD.replace("(at 10 8) (layer \"F.Cu\")", "(at 10 8) (layer \"B.Cu\")"),
    );
    let (_, said) = check(&dir, "w.kicad_pcb");
    // On the bottom the word meets the track of `B` and the via, which spans
    // both faces; the track of `A` and the pad stand on the top.
    assert_eq!(
        word_rows(&said),
        [
            "word 'TOP' ↔ trace 'B': Clearance violation: 0.00mm actual, 0.13mm required",
            "word 'TOP' ↔ via 'A': Clearance violation: 0.08mm actual, 0.13mm required",
        ],
        "{said}"
    );
}

#[test]
fn the_saved_design_is_checked_the_same_and_a_net_that_asks_more_gets_it() {
    // The track on no net is left out: `from-kicad` writes it on a net called
    // `unknown`, and a net is measured.
    let dir = board(
        "saved",
        &BOARD.replace(
            "  (segment (start 5 7.6) (end 11 7.6) (width 0.25) (layer \"F.Cu\") (net 0))\n",
            "",
        ),
    );
    let (_, from_board) = check(&dir, "w.kicad_pcb");
    run(&dir, &["from-kicad", "w.kicad_pcb", "-o", "w.cypcb"]);
    let (_, from_design) = check(&dir, "w.cypcb");
    assert_eq!(word_rows(&from_board).len(), 4, "{from_board}");
    assert_eq!(
        word_rows(&from_board),
        word_rows(&from_design),
        "{from_design}"
    );

    let design = std::fs::read_to_string(dir.join("w.cypcb")).expect("from-kicad wrote");
    assert!(design.contains("net B {"), "{design}");
    std::fs::write(
        dir.join("hv.cypcb"),
        design.replace("net B {", "net B [clearance 0.5mm] {"),
    )
    .expect("the fixture is writable");
    let (_, said) = check(&dir, "hv.cypcb");
    assert!(
        word_rows(&said).contains(
            &"word 'TOP' ↔ P1: Clearance violation: 0.10mm actual, 0.50mm required".to_string()
        ),
        "{said}"
    );

    // A pad that states its own figure keeps it, in place of its net's.
    let own = design
        .replace("net B {", "net B [clearance 0.5mm] {")
        .replace(" on copper", " clearance 0.4mm on copper");
    assert_ne!(own, design.replace("net B {", "net B [clearance 0.5mm] {"));
    std::fs::write(dir.join("own.cypcb"), own).expect("the fixture is writable");
    let (_, said) = check(&dir, "own.cypcb");
    assert!(
        word_rows(&said).contains(
            &"word 'TOP' ↔ P1: Clearance violation: 0.10mm actual, 0.40mm required".to_string()
        ),
        "{said}"
    );
}
