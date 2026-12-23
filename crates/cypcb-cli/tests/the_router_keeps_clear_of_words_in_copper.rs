//! `route` keeps its tracks clear of words in copper.
//!
//! `cargo test -p cypcb-cli --test the_router_keeps_clear_of_words_in_copper`
//!
//! A word etched into a copper layer is copper of no net. The pour kept clear
//! of it and `check` measured it, and the router did not see it: a net with a
//! word between its two pads was routed straight through the letters, which
//! joins the word to the net, and `check` then failed the board the router
//! had just made.

use std::path::Path;
use std::process::Command;

/// Two parts 20 mm apart on one net, and `WALL` between them on the top, 4 mm
/// tall in 0.4 mm strokes, standing across the straight line from pad to pad.
const DESIGN: &str = r#"version 1

board walled {
    size 30mm x 20mm
    layers 2
}

component R1 resistor "0402" {
    at 5mm, 10mm
}

component R2 resistor "0402" {
    at 25mm, 10mm
}

net SIG {
    R1.2
    R2.1
}

text "WALL" {
    at 15mm, 10mm
    layer top
    height 4mm
    copper 0.4mm
}
"#;

fn run(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .current_dir(dir)
        .env_remove("RUST_LOG")
        .env_remove("FREEROUTING_JAR")
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    (output.status.success(), said)
}

/// Each row `check` gives about a word.
fn word_rows(said: &str) -> Vec<String> {
    said.lines()
        .filter_map(|line| line.find("word '").map(|at| line[at..].to_string()))
        .collect()
}

/// The same word again on the bottom, so neither side is a way through.
const ON_THE_BOTTOM: &str = r#"
text "WALL" {
    at 15mm, 10mm
    layer bottom
    height 4mm
    copper 0.4mm
}
"#;

/// Route the design, with `more` added to it, then check what was written.
fn route_then_check(who: &str, more: &str) -> (String, String, String) {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-route-words-{who}"));
    let design = format!("{DESIGN}{more}");
    std::fs::write(dir.join("w.cypcb"), &design).expect("the fixture is writable");

    let (routed, route_said) = run(&dir, &["route", "w.cypcb"]);
    assert!(routed, "the board routes: {route_said}");
    let written =
        std::fs::read_to_string(dir.join("w.routed.cypcb")).expect("the routed design is on disk");
    let (_, check_said) = run(&dir, &["check", "w.routed.cypcb"]);
    (route_said, written, check_said)
}

#[test]
fn a_route_goes_around_a_word_on_the_top() {
    let (route_said, written, check_said) = route_then_check("top", "");
    assert!(
        written.contains("trace "),
        "the net is routed, not dropped: {route_said}\n{written}"
    );
    assert_eq!(
        word_rows(&check_said),
        Vec::<String>::new(),
        "no copper of the route is too near the word:\n{check_said}"
    );
}

#[test]
fn a_route_goes_around_a_word_on_both_sides() {
    let (route_said, written, check_said) = route_then_check("both", ON_THE_BOTTOM);
    assert!(
        written.contains("trace "),
        "the net is routed, not dropped: {route_said}\n{written}"
    );
    assert_eq!(
        word_rows(&check_said),
        Vec::<String>::new(),
        "no copper of the route is too near the word:\n{check_said}"
    );
}

#[test]
fn the_word_is_still_in_the_routed_design() {
    // The control: the rows above are empty because the route kept clear, not
    // because the word fell out of the design on the way through `route`.
    let (_, written, _) = route_then_check("kept", ON_THE_BOTTOM);
    assert_eq!(written.matches("text \"WALL\"").count(), 2, "{written}");
    assert!(written.contains("copper 0.4"), "{written}");
}
