//! `cypcb route` on a net whose plane reaches some of its pins and not others.
//!
//! `cargo test -p cypcb-cli --test a_pin_off_the_plane_gets_a_track_to_it`
//!
//! The pins a plane covers need no track and were taken off the net before it was
//! routed. The rest were then joined to each other and never to the plane, and
//! a net with one pin left over was not routed at all: the router wrote a file
//! and said nothing, and the pin stayed open.

use std::process::Command;

/// A ground plane on the right half of the top, and a part at each place with
/// pin 1 on GND and pin 2 on a net of its own with a partner.
fn design(places: &[(f64, f64)]) -> String {
    let mut out = String::from("version 1\n\nboard b {\n    size 40mm x 30mm\n    layers 2\n}\n\n");
    let mut ground = String::from("net GND {\n");
    for (i, (x, y)) in places.iter().enumerate() {
        let n = i + 1;
        out += &format!("component J{n} connector \"0805\" {{\n    at {x}mm, {y}mm\n}}\n\n");
        ground += &format!("    J{n}.1\n");
    }
    out + &ground
        + "}\n\nzone GND {\n    bounds 22mm, 1mm to 39mm, 29mm\n    layer top\n    net GND\n}\n"
}

/// The GND pins `check` calls unrouted or cut off, after `route --fast`.
fn open_after_routing(name: &str, places: &[(f64, f64)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("cypcb-plane-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a directory");
    let (path, routed) = (dir.join("board.cypcb"), dir.join("routed.cypcb"));
    std::fs::write(&path, design(places)).expect("a design");
    let cypcb = || Command::new(env!("CARGO_BIN_EXE_cypcb"));
    let out = cypcb()
        .args(["route", "--fast", "-o"])
        .arg(&routed)
        .arg(&path)
        .output()
        .expect("runs");
    assert!(routed.exists(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = cypcb()
        .args(["check", "-o", "json"])
        .arg(&routed)
        .output()
        .expect("runs");
    std::fs::remove_dir_all(&dir).expect("cleans up");
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect("a report");
    report["violations"]
        .as_array()
        .expect("rows")
        .iter()
        .filter(|row| row["kind"] == "unrouted-pin" || row["kind"] == "net-split")
        .map(|row| row["message"].as_str().expect("a message").to_string())
        .collect()
}

#[test]
fn one_pin_off_the_plane() {
    let open = open_after_routing("one", &[(10.0, 15.0), (30.0, 15.0)]);
    assert!(open.is_empty(), "{open:?}");
}

#[test]
fn two_pins_off_the_plane() {
    let places = [(10.0, 8.0), (10.0, 22.0), (30.0, 5.0), (30.0, 25.0)];
    let open = open_after_routing("two", &places);
    assert!(open.is_empty(), "{open:?}");
}
