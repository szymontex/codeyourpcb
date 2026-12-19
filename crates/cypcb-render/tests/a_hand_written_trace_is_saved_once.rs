//! A save adds the copper the text does not state, and takes out what the text
//! states and the board no longer has.
//!
//! `cargo test -p cypcb-render --test a_hand_written_trace_is_saved_once`
//!
//! The browser put every trace of the board in its own section at the end of
//! the text, the hand-written ones included, which stayed in the text as well.
//! Two saves made two copies of each, and deleting one on the screen deleted it
//! until the next load.

use cypcb_render::PcbEngine;

const TEXT: &str = r#"version 1

board b {
    size 60mm x 40mm
    layers 2
}

net A
net B

// the supply, by hand
trace A {
    width 1mm
    path 5mm,5mm -> 30mm,5mm
    via 30mm,5mm
    layer Bottom
    path 30mm,5mm -> 30mm,20mm
}

trace B {
    layer Top
    width 0.3mm
    arc start 20mm,30mm centre 25mm,30mm sweep 90
}
"#;

fn loaded(text: &str) -> PcbEngine {
    let mut engine = PcbEngine::new();
    assert_eq!(engine.load_source(text), "");
    engine
}

fn saved(engine: &mut PcbEngine, text: &str) -> (String, String) {
    let answer: serde_json::Value =
        serde_json::from_str(&engine.copper_to_save(text)).expect("an answer");
    let part = |name: &str| answer[name].as_str().expect("text").to_string();
    (part("source"), part("traces"))
}

/// The copper on the board, whatever blocks it was written in.
fn copper(engine: &mut PcbEngine) -> String {
    engine.export_traces_as_dsl()
}

fn id_at(engine: &mut PcbEngine, x_mm: i64, y_mm: i64) -> u32 {
    let id = engine.get_trace_at_point(x_mm * 1_000_000, y_mm * 1_000_000, 1000);
    assert_ne!(id, u32::MAX, "copper at {x_mm}, {y_mm}");
    id
}

#[test]
fn a_board_nobody_touched_adds_nothing() {
    let mut engine = loaded(TEXT);
    assert_eq!(saved(&mut engine, TEXT), (TEXT.to_string(), String::new()));
}

#[test]
fn a_trace_drawn_on_the_screen_is_the_only_one_written() {
    let mut engine = loaded(TEXT);
    let drawn = [5_000_000, 35_000_000, 50_000_000, 35_000_000];
    engine.add_trace("B", "Top", 200_000, &drawn);
    let (source, traces) = saved(&mut engine, TEXT);
    assert_eq!(source, TEXT);
    assert_eq!(traces.matches("trace ").count(), 1, "{traces}");
    assert!(traces.contains("path 5.000000mm,35.000000mm -> 50.000000mm,35.000000mm"));
    // The two together are the board, and saving that adds nothing.
    let mut again = loaded(&format!("{source}\n{traces}"));
    assert_eq!(copper(&mut again), copper(&mut engine));
}

#[test]
fn a_deleted_trace_leaves_the_text_and_what_stood_beside_it_stays() {
    let mut engine = loaded(TEXT);
    let top = id_at(&mut engine, 10, 5);
    let ticket = engine.take_trace(top);
    let (source, traces) = saved(&mut engine, TEXT);
    assert!(!source.contains("trace A"), "{source}");
    assert!(source.contains("// the supply, by hand") && source.contains("trace B"));
    let mut again = loaded(&format!("{source}\n{traces}"));
    assert_eq!(copper(&mut again), copper(&mut engine));
    assert!(traces.contains("via 30.000000mm,5.000000mm"), "{traces}");

    // Undone after the text was changed: the block is gone, so it is written.
    engine.restore_trace(ticket);
    let (source, traces) = saved(&mut engine, &source);
    assert_eq!(traces.matches("trace A").count(), 3, "{traces}");
    let mut again = loaded(&format!("{source}\n{traces}"));
    assert_eq!(copper(&mut again), copper(&mut engine));
}

#[test]
fn a_moved_trace_is_where_it_was_moved_to_and_nowhere_else() {
    let mut engine = loaded(TEXT);
    let arc = id_at(&mut engine, 20, 30);
    engine.edit_trace(arc, "[20000000,30000000,25000000,35000000,0]");
    let (source, traces) = saved(&mut engine, TEXT);
    assert!(!source.contains("arc") && source.contains("trace A"));
    let mut again = loaded(&format!("{source}\n{traces}"));
    assert_eq!(copper(&mut again), copper(&mut engine));
}

#[test]
fn a_file_that_already_holds_copies_gets_no_more() {
    let copy = "trace A {\n    layer Bottom\n    width 1mm\n    path 30mm,5mm -> 30mm,20mm\n}\n";
    // What the engine reads is the text without the section the copies are in.
    let mut engine = loaded(&format!("{TEXT}\n{copy}\n{copy}"));
    assert_eq!(saved(&mut engine, TEXT), (TEXT.to_string(), String::new()));
}

/// A save can come before the editor's text has been read back.
#[test]
fn a_trace_typed_since_the_last_load_is_not_taken_for_a_deleted_one() {
    let mut engine = loaded(TEXT);
    let typed = format!("{TEXT}\ntrace B {{\n    layer Top\n    path 5mm,38mm -> 9mm,38mm\n}}\n");
    assert_eq!(saved(&mut engine, &typed), (typed.clone(), String::new()));
}

#[test]
fn one_of_two_alike_is_deleted_and_one_stays() {
    let twice = "version 1\nboard b {\n    size 60mm x 40mm\n    layers 2\n}\nnet A\n\
                 trace A {\n    width 1mm\n    path 5mm,5mm -> 30mm,5mm\n}\n\
                 trace A {\n    width 1mm\n    path 5mm,5mm -> 30mm,5mm\n}\n";
    let mut engine = loaded(twice);
    let one = id_at(&mut engine, 10, 5);
    engine.take_trace(one);
    let (source, traces) = saved(&mut engine, twice);
    assert_eq!(source.matches("trace A").count(), 1, "{source}");
    assert_eq!(traces, "");
}

/// The pins such a trace joins are in the imported file, so the text has to be
/// read with the files it was loaded with.
#[test]
fn a_trace_between_the_pins_of_an_imported_module_is_not_written_again() {
    let files = r#"{"lib.cypcb": "version 1\nmodule Pair {\n    pin IN\n    component R1 resistor \"0402\" {\n        at 0mm, 0mm\n    }\n    component R2 resistor \"0402\" {\n        at 10mm, 0mm\n    }\n    net IN { R1.1 R2.1 }\n}\n"}"#;
    let text = r#"version 1
import Pair from "lib.cypcb"
board b {
    size 60mm x 40mm
    layers 2
}
net SIG
use Pair as P at 10mm, 10mm { IN = SIG }
trace SIG {
    from P_R1.1
    to P_R2.1
    layer Top
    width 0.3mm
}
"#;
    let mut engine = PcbEngine::new();
    assert_eq!(engine.load_source_with_imports(text, files), "");
    assert_eq!(engine.trace_count(), 1);
    assert_eq!(saved(&mut engine, text), (text.to_string(), String::new()));
}
