//! Each pad of a part is held to the clearance of its own net.
//!
//! `cargo test -p cypcb-cli --test a_pad_asks_the_clearance_of_its_own_net`
//!
//! A part names several nets through its pins, and `check` used to hold every
//! pad of it to the strictest of them. On `mains-sequencer` that put the mains
//! clearance round a relay's coil and its unused contact, and 57 rows stood
//! where each track was as far from each pad as the two nets ask. KiCad's
//! clearance belongs to the net of each item, and so does this one's: a pad
//! asks for its own net's rule, the other copper for its own, and the pair for
//! the larger of the two.
//!
//! Every board here has a part `U1` with a pad on `HV`, which states 1mm, and a
//! pad on `SIG`, which states nothing. Copper 0.3mm from the `SIG` pad clears
//! the 0.127mm floor; the same copper 0.3mm from the `HV` pad does not.

use std::path::PathBuf;
use std::process::Command;

/// The board, with what is laid beside `U1` put in.
fn board(beside: &str) -> String {
    format!(
        r#"version 1

board pads {{
    size 30mm x 30mm
    layers 2
}}

footprint PAIR {{
    pad 1 rect at -5mm, 0mm size 1mm x 1mm
    pad 2 rect at 5mm, 0mm size 1mm x 1mm
}}

// The same pair with its second pad 0.3mm lower.
footprint PAIR_LOW {{
    pad 1 rect at -5mm, 0mm size 1mm x 1mm
    pad 2 rect at 5mm, -0.3mm size 1mm x 1mm
}}

component U1 generic "PAIR" {{
    at 15mm, 15mm
}}

net HV [clearance 1mm] {{
    U1.1
}}

net SIG {{
    U1.2
}}
{beside}"#
    )
}

/// A track on a net of its own, 0.2mm wide, running up the board at `x`.
/// `stated` goes after the net's name: nothing, or a clearance of its own.
fn track_at(x: &str, stated: &str) -> String {
    format!(
        r#"
net C{stated} {{
}}

trace C {{
    layer Top
    width 0.2mm
    path {x}, 5mm -> {x}, 25mm
}}
"#
    )
}

fn check(name: &str, source: &str) -> String {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-pad-clearance-{name}"));
    let path: PathBuf = dir.join("board.cypcb");
    std::fs::write(&path, source).expect("the fixture is writable");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .arg("check")
        .arg(&path)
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

/// A via 0.6mm across on a net of its own, its centre at `x` level with the
/// pads.
fn via_at(x: &str, stated: &str) -> String {
    format!(
        r#"
net C{stated} {{
}}

trace C {{
    via {x},15mm drill 0.3mm
}}
"#
    )
}

/// The clearance rows `check` printed against `U1`.
fn rows_at_u1(said: &str) -> Vec<&str> {
    said.lines()
        .filter(|line| line.contains("U1") && line.contains("Clearance violation"))
        .collect()
}

#[test]
fn a_track_beside_a_pad_of_a_net_that_states_nothing_is_held_to_the_floor() {
    // The `SIG` pad's right side is at x=20.5; the track's copper starts at
    // 20.9 - 0.1, so 0.3mm of board lies between them, and 10mm between the
    // track and the `HV` pad.
    let said = check("quiet", &board(&track_at("20.9mm", "")));
    assert!(
        rows_at_u1(&said).is_empty(),
        "0.3mm from a pad on a net that states nothing clears the 0.127mm \
         floor, whatever another pad of the part asks:\n{said}"
    );
}

#[test]
fn a_row_beside_a_pad_says_what_that_pad_asks() {
    // 0.05mm from the `SIG` pad: inside the floor, and the row names the
    // floor, not the 1mm of the part's other pad.
    let said = check("floor", &board(&track_at("20.65mm", "")));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "one place breaks the floor:\n{said}");
    assert!(
        rows[0].contains("0.05mm actual, 0.13mm required"),
        "the row says what the two nets there ask:\n{said}"
    );
}

#[test]
fn a_track_beside_the_pad_of_the_net_that_states_a_clearance_is_held_to_it() {
    // The same track, the same 0.3mm, beside the `HV` pad.
    let said = check("loud", &board(&track_at("10.9mm", "")));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "one place breaks the rule:\n{said}");
    assert!(
        rows[0].contains("0.30mm actual, 1.00mm required"),
        "the `HV` pad asks for its 1mm:\n{said}"
    );
}

#[test]
fn a_track_that_states_a_clearance_is_held_to_it_beside_any_pad() {
    // The quiet track again, on a net that asks 1mm itself.
    let said = check("own", &board(&track_at("20.9mm", " [clearance 1mm]")));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "one place breaks the rule:\n{said}");
    assert!(
        rows[0].contains("0.30mm actual, 1.00mm required"),
        "the track asks for its 1mm beside a pad that asks nothing:\n{said}"
    );
}

#[test]
fn a_via_is_held_to_what_it_and_the_pad_beside_it_ask() {
    // The via's edge is 0.6mm from the pad: past the floor, inside 1mm.
    let quiet = check("via-quiet", &board(&via_at("21.4mm", "")));
    assert!(
        rows_at_u1(&quiet).is_empty(),
        "a via beside the `SIG` pad clears the floor:\n{quiet}"
    );
    for (name, beside) in [
        ("via-hv", via_at("11.4mm", "")),
        ("via-own", via_at("21.4mm", " [clearance 1mm]")),
    ] {
        let said = check(name, &board(&beside));
        let rows = rows_at_u1(&said);
        assert_eq!(rows.len(), 1, "{name}: one place breaks the rule:\n{said}");
        assert!(
            rows[0].contains("0.60mm actual, 1.00mm required"),
            "{name}: the pair asks for the larger of the two:\n{said}"
        );
    }
}

#[test]
fn two_parts_are_measured_at_the_pair_that_breaks_its_rule() {
    // `U2` sits 1.5mm above `U1`. Its first pad, on `E`, is 0.5mm from the
    // `HV` pad, which asks 1mm. Its second, on `D`, is 0.2mm from the `SIG`
    // pad, which clears the floor. The nearest pair is not the one at fault.
    let said = check(
        "parts",
        &board(
            r#"
component U2 generic "PAIR_LOW" {
    at 15mm, 16.5mm
}

net E {
    U2.1
}

net D {
    U2.2
}
"#,
        ),
    );
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "one pair of pads breaks its rule:\n{said}");
    assert!(
        rows[0].contains("U2") && rows[0].contains("0.50mm actual, 1.00mm required"),
        "the row is the `HV` pad against `U2.1`, 0.5mm apart, and not the \
         nearer pair, which clears its own floor:\n{said}"
    );
}

#[test]
fn a_via_between_two_pads_is_measured_at_the_one_that_asks_more() {
    // `U3` has a pad on `HV2`, which asks 1mm, 0.5mm left of the via's edge,
    // and a pad on `SIG2` 0.2mm right of it. The nearer pad clears the floor.
    let said = check(
        "via-between",
        &board(
            r#"
footprint NEAR {
    pad 1 rect at -1.3mm, 0mm size 1mm x 1mm
    pad 2 rect at 1mm, 0mm size 1mm x 1mm
}

component U3 generic "NEAR" {
    at 15mm, 25mm
}

net HV2 [clearance 1mm] {
    U3.1
}

net SIG2 {
    U3.2
}

net C {
}

trace C {
    via 15mm,25mm drill 0.3mm
}
"#,
        ),
    );
    let rows: Vec<&str> = said
        .lines()
        .filter(|line| line.contains("U3") && line.contains("Clearance violation"))
        .collect();
    assert_eq!(rows.len(), 1, "one pad is too near the via:\n{said}");
    assert!(
        rows[0].contains("0.50mm actual, 1.00mm required"),
        "the row is the `HV2` pad, 0.5mm away, and not the nearer one:\n{said}"
    );
}

#[test]
fn a_teardrop_is_held_to_what_the_pad_beside_it_asks() {
    // A round pad on `C` 1.2mm above the `HV` pad, its track running right
    // from it. The teardrop where they meet comes 0.8mm from the `HV` pad.
    let source = board(
        r#"
footprint DOT {
    pad 1 circle at 0mm, 0mm size 1mm x 1mm
}

component P1 generic "DOT" {
    at 9mm, 16.7mm
}

net C {
    P1.1
}

trace C {
    layer Top
    width 0.2mm
    path 9mm, 16.7mm -> 25mm, 16.7mm
}
"#,
    )
    .replacen("    layers 2\n", "    layers 2\n    teardrops\n", 1);
    let said = check("teardrop", &source);
    let rows: Vec<&str> = said
        .lines()
        .filter(|line| line.contains("teardrop 'C' ↔ U1"))
        .collect();
    assert_eq!(
        rows.len(),
        1,
        "the teardrop is too near the `HV` pad:\n{said}"
    );
    assert!(
        rows[0].contains("0.80mm actual, 1.00mm required"),
        "the `HV` pad asks for its 1mm against the teardrop:\n{said}"
    );
}
