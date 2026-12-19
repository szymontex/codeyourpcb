//! `cypcb check` on two pours over the same ground.
//!
//! `cargo test -p cypcb-cli --test a_pour_of_higher_priority_is_not_a_short`
//!
//! With a priority the lower pour gives way and nothing is shorted, so nothing
//! is reported. What it gives up it no longer connects: a ground pin standing in
//! the supply island is on no copper of its net, and has to be reported once the
//! short that used to cover for it is gone.

use std::process::Command;

fn design(priority: &str, pins: &str, side: &str) -> String {
    format!(
        "version 1\n\nboard b {{\n    size 40mm x 30mm\n    layers 2\n}}\n\n{pins}\n\
         zone GND {{\n    bounds 1mm, 1mm to 39mm, 29mm\n    layer {side}\n    net GND\n}}\n\n\
         zone VCC {{\n    bounds 10mm, 10mm to 20mm, 20mm\n    layer top\n    net VCC\n{priority}}}\n"
    )
}

/// The rows of `cypcb check` on the design, routed first when `route` says so.
fn rows_of(name: &str, source: &str, route: bool) -> Vec<serde_json::Value> {
    let dir = std::env::temp_dir().join(format!("cypcb-pours-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let mut path = dir.join("board.cypcb");
    std::fs::write(&path, source).expect("a design");
    let cypcb = || Command::new(env!("CARGO_BIN_EXE_cypcb"));
    if route {
        let routed = dir.join("routed.cypcb");
        let out = cypcb()
            .args(["route", "--fast", "-o"])
            .arg(&routed)
            .arg(&path)
            .output()
            .expect("runs");
        assert!(
            routed.exists(),
            "routes: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        path = routed;
    }
    let out = cypcb()
        .args(["check", "-o", "json"])
        .arg(&path)
        .output()
        .expect("runs");
    std::fs::remove_dir_all(&dir).expect("cleans up");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    report["violations"].as_array().expect("rows").clone()
}

fn check(name: &str, priority: &str, pins: &str, side: &str) -> Vec<serde_json::Value> {
    rows_of(name, &design(priority, pins, side), false)
}

fn of_kind<'a>(rows: &'a [serde_json::Value], kind: &str) -> Vec<&'a str> {
    rows.iter()
        .filter(|row| row["kind"] == kind)
        .map(|row| row["message"].as_str().expect("a message"))
        .collect()
}

const NETS: &str = "net GND {\n}\n\nnet VCC {\n}\n";

#[test]
fn the_overlap_is_a_short_until_a_priority_decides_it() {
    let undecided = check("undecided", "", NETS, "top");
    let shorts = of_kind(&undecided, "clearance");
    assert_eq!(shorts.len(), 1, "{undecided:?}");
    assert!(
        shorts[0].contains("pour 'GND'") && shorts[0].contains("pour 'VCC'"),
        "both pours are named: {}",
        shorts[0]
    );
    let decided = check("decided", "    priority 1\n", NETS, "top");
    assert!(of_kind(&decided, "clearance").is_empty(), "{decided:?}");
}

/// Two parts with a pin each on GND: one in the island, the other at `second`.
fn parts(footprint: &str, second: &str) -> String {
    format!(
        "component J1 connector \"{footprint}\" {{\n    at 15mm, 15mm\n}}\n\n\
         component J2 connector \"{footprint}\" {{\n    at {second}\n}}\n\n\
         net GND {{\n    J1.1\n    J2.1\n}}\n\nnet VCC {{\n    J1.2\n    J2.2\n}}\n"
    )
}

/// The rows of these two kinds that name J1's ground pin.
fn about_the_pin(rows: &[serde_json::Value]) -> (usize, usize) {
    let count = |kind| {
        of_kind(rows, kind)
            .into_iter()
            .filter(|message| message.contains("J1.1"))
            .count()
    };
    (count("unrouted-pin"), count("net-split"))
}

const HIGHER: &str = "    priority 1\n";
const OUTSIDE: &str = "30mm, 15mm";

#[test]
fn a_ground_pin_in_the_island_is_not_on_the_plane() {
    let rows = check("surface", HIGHER, &parts("0805", OUTSIDE), "top");
    assert_eq!(about_the_pin(&rows), (1, 0), "nothing reaches it: {rows:?}");
    // Drilled, with the plane on the other side too: it meets the plane there.
    let rows = check("drilled", HIGHER, &parts("PIN-HDR-1x2", OUTSIDE), "all");
    assert_eq!(about_the_pin(&rows), (0, 0), "{rows:?}");
}

#[test]
fn the_router_joins_ground_pins_that_stand_in_the_island() {
    let source = design(HIGHER, &parts("0805", "15mm, 12mm"), "top");
    let before = rows_of("unjoined", &source, false);
    assert_eq!(about_the_pin(&before), (1, 0), "{before:?}");
    let after = rows_of("joined", &source, true);
    assert_eq!(about_the_pin(&after), (0, 0), "{after:?}");
}
