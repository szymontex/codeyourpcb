//! What the design accepts, through the engine the browser runs.
//!
//! `cargo test -p cypcb-render --test an_accepted_finding_reaches_the_browser`

#![cfg(feature = "native")]

use cypcb_render::PcbEngine;

const BOARD: &str = "version 1\nboard b {\n    size 20mm x 20mm\n    layers 2\n}\n\
                     component J1 connector \"PIN-HDR-1x2\" { value \"A\" at 9mm, 9mm }\n";

fn accepted(engine: &mut PcbEngine) -> Vec<serde_json::Value> {
    let snapshot: serde_json::Value =
        serde_json::from_str(&engine.get_snapshot()).expect("the snapshot is JSON");
    snapshot["accepted"].as_array().expect("a list").clone()
}

#[test]
fn the_snapshot_names_it_and_a_stale_statement_is_a_diagnostic() {
    let mut engine = PcbEngine::new();
    assert_eq!(engine.load_source(BOARD), "");
    let before = engine.violation_count();
    assert_eq!(engine.get_diagnostics_json(), "[]");

    let accepts = "accept \"unconnected-pin\" on J1.1 because \"spare\"\n\
                   accept \"unconnected-pin\" on J7.1 because \"gone\"\n";
    assert_eq!(engine.load_source(&format!("{BOARD}{accepts}")), "");
    assert_eq!(engine.violation_count(), before - 1);
    let shown = accepted(&mut engine);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0]["reason"], "spare");
    assert_eq!(shown[0]["finding"]["kind"], "unconnected-pin");
    let said = engine.get_diagnostics_json();
    assert!(said.contains("no part `J7`"), "{said}");
    assert!(said.contains("\"line\":8"), "{said}");

    // Nothing of it is left for the next board.
    assert_eq!(engine.load_source(BOARD), "");
    assert_eq!(accepted(&mut engine).len(), 0);
    assert_eq!(engine.get_diagnostics_json(), "[]");
}
