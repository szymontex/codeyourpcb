//! What `route` writes holds no copper nearer than the rules allow.
//!
//! `cargo test --release -p cypcb-cli --test what_route_ships_touches_nothing`
//!
//! The three boards the negotiating router could not lay without a short:
//! until 2026-12-19 `route` wrote 5 shorts on `esp32_starter`, one on
//! `mains-sequencer` with 62 pins on no copper, and 11 on `stm32_breakout`.

use std::path::Path;
use std::process::Command;

#[derive(Debug, PartialEq)]
struct Found {
    shorts: usize,
    open_pins: usize,
    split_nets: usize,
}

/// `route` with `flags`, and `check` on what it wrote.
fn route(fixture: &str, flags: &[&str]) -> (String, Found) {
    let dir = cypcb_fixtures::scratch_dir("cypcb-ships");
    let board = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(fixture);
    let routed = dir.join(board.file_name().expect("a file"));
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .arg("route")
        .args(flags)
        .arg("-o")
        .arg(&routed)
        .arg(&board)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(output.status.success(), "routing failed:\n{said}");
    let check = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["check", "-o", "json"])
        .arg(&routed)
        .output()
        .expect("the binary runs");
    let report: serde_json::Value =
        serde_json::from_slice(&check.stdout).expect("check prints JSON");
    let violations = report["violations"].as_array().expect("a list");
    let count = |kind: &str| violations.iter().filter(|v| v["kind"] == kind).count();
    let found = Found {
        shorts: violations
            .iter()
            .filter(|v| v["kind"] == "clearance" && v["actual_mm"] == 0.0)
            .count(),
        open_pins: count("unrouted-pin"),
        split_nets: count("net-split"),
    };
    (said, found)
}

const WHOLE: Found = Found {
    shorts: 0,
    open_pins: 0,
    split_nets: 0,
};

#[test]
fn esp32_starter_is_whole_with_the_variants_and_without() {
    for flags in [&["--fast"][..], &[]] {
        let (said, found) = route("tests/fixtures/benchmark/esp32_starter.cypcb", flags);
        assert_eq!(found, WHOLE, "{flags:?}: {said}");
    }
}

#[test]
fn mains_sequencer_is_whole() {
    let (said, found) = route("examples/mains-sequencer.cypcb", &[]);
    assert_eq!(found, WHOLE, "{said}");
}

#[test]
fn stm32_breakout_is_whole() {
    let (said, found) = route("tests/fixtures/benchmark/stm32_breakout.kicad_pcb", &[]);
    assert_eq!(found, WHOLE, "{said}");
}
