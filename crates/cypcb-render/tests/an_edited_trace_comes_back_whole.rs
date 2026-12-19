//! Undoing an edit of a trace gives back the copper that was there.
//!
//! `cargo test -p cypcb-render --test an_edited_trace_comes_back_whole`
//!
//! The browser edited a trace by removing it and adding one from its net, its
//! layer and a single width. A locked trace came back unlocked, a neck was
//! gone, an arc was a dozen chords, and a net that ran at several widths came
//! back at one. It came back under a new id too, so the step before it in the
//! undo history no longer found its trace.

use cypcb_render::PcbEngine;

const BOARD: &str = r#"version 1
board b {
    size 60mm x 40mm
    layers 2
}
footprint ONE {
    pad 1 rect at 0mm, 0mm size 1mm x 1mm
}
component J1 connector "ONE" { at 5mm, 10mm }
net POWER { J1.1 }
net BEND
trace POWER {
    layer Top
    width 2mm
    neck 0.8mm for 4mm
    locked
    path 5mm,10mm -> 35mm,10mm
}
trace BEND {
    layer Top
    width 0.3mm
    arc start 20mm,30mm centre 25mm,30mm sweep 90
}
"#;

fn engine() -> PcbEngine {
    let mut engine = PcbEngine::new();
    assert_eq!(engine.load_source(BOARD), "");
    engine
}

fn id_of(engine: &mut PcbEngine, net: &str) -> u32 {
    let board = engine.build_snapshot();
    let found = board.traces.iter().find(|trace| trace.net_name == net);
    found.unwrap_or_else(|| panic!("{net} has a trace")).id
}

#[test]
fn a_removed_trace_is_put_back_under_its_own_id() {
    let mut engine = engine();
    let before = engine.export_traces_as_dsl();
    let found = engine.run_drc_incremental();
    for (net, y) in [("POWER", 10_000_000), ("BEND", 30_000_000)] {
        let id = id_of(&mut engine, net);
        let ticket = engine.take_trace(id);
        assert_ne!(ticket, u32::MAX, "{net}");
        assert_eq!(engine.trace_count(), 1, "{net} is off the board");
        assert_ne!(engine.export_traces_as_dsl(), before);
        assert_eq!(engine.restore_trace(ticket), id, "{net}");
        assert_eq!(engine.export_traces_as_dsl(), before, "{net}");
        // The index the pointer looks in knows it is back, and the checker
        // knows whose it is: POWER lies on its own pad.
        assert_eq!(engine.get_trace_at_point(20_000_000, y, 1000), id, "{net}");
        assert_eq!(engine.run_drc_incremental(), found, "{net}");
    }
}

#[test]
fn an_edit_keeps_everything_but_the_segments() {
    let mut engine = engine();
    let before = engine.export_traces_as_dsl();
    let id = id_of(&mut engine, "POWER");
    let ticket = engine.edit_trace(
        id,
        "[5000000,15000000,30000000,15000000,0, 30000000,15000000,35000000,15000000,400000]",
    );
    assert_ne!(ticket, u32::MAX);

    let board = engine.build_snapshot();
    let trace = board.traces.iter().find(|t| t.id == id).expect("same id");
    assert!(trace.locked);
    assert_eq!(
        (trace.net_name.as_str(), trace.width),
        ("POWER", 2_000_000.0)
    );
    let widths: Vec<Option<f64>> = trace.segments.iter().map(|s| s.width).collect();
    assert_eq!(widths, [None, Some(400_000.0)]);
    assert!(engine
        .export_traces_as_dsl()
        .contains("neck 0.800000mm for 4.000000mm"));
    assert_eq!(
        engine.get_trace_at_point(20_000_000, 10_000_000, 1000),
        u32::MAX
    );

    assert_eq!(engine.restore_trace(ticket), id);
    assert_eq!(engine.export_traces_as_dsl(), before);
}

#[test]
fn an_arc_moved_by_hand_is_no_longer_that_arc() {
    let mut engine = engine();
    let before = engine.export_traces_as_dsl();
    let id = id_of(&mut engine, "BEND");
    let ticket = engine.edit_trace(id, "[20000000,30000000,25000000,35000000,0]");
    assert!(!engine.export_traces_as_dsl().contains("arc"));
    assert_eq!(engine.restore_trace(ticket), id);
    assert_eq!(engine.export_traces_as_dsl(), before);
}

#[test]
fn what_cannot_be_edited_is_left_alone() {
    let mut engine = engine();
    let before = engine.export_traces_as_dsl();
    let id = id_of(&mut engine, "POWER");
    for segments in ["[]", "[1,2,3,4]", "not json"] {
        assert_eq!(engine.edit_trace(id, segments), u32::MAX, "{segments}");
    }
    assert_eq!(engine.edit_trace(987_654, "[0,0,1,1,0]"), u32::MAX);
    assert_eq!(engine.take_trace(987_654), u32::MAX);
    assert_eq!(engine.restore_trace(0), u32::MAX);
    assert_eq!(engine.export_traces_as_dsl(), before);
}

#[test]
fn a_ticket_does_not_outlive_its_board() {
    let mut engine = engine();
    let id = id_of(&mut engine, "POWER");
    let ticket = engine.take_trace(id);
    assert_eq!(engine.load_source(BOARD), "");
    assert_eq!(engine.restore_trace(ticket), u32::MAX);
    assert_eq!(engine.trace_count(), 2);
}
