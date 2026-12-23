//! A pin whose track ends on the copper drawn on its pad is reached.
//!
//! `cargo test -p cypcb-cli --test a_pin_is_reached_through_its_drawn_copper`
//!
//! The copper drawn on a `custom` pad is the pad's copper: a track that ends on
//! it joins the pin. Until 2026-12-23 the rules that ask whether a pin is
//! joined looked at the anchor alone, and `check` said 9 pins of `J305` on
//! `issue5093`, a board of KiCad's own tests, were on a net no copper reaches,
//! where KiCad 10.0.6 finds every item connected.
//!
//! The board: `U1` at 10,10 with one custom pad on `A`, a 0.3mm square anchor
//! with a bar drawn from it 3mm to the right, 0.4mm high, and `U2` at 20,10, a
//! plain pad on `A`. A track on `A` runs from `U2` to wherever a test ends it.

use std::path::PathBuf;
use std::process::Command;

/// The board, the track on `A` ending at `x` on the line y = 10, and `extra`.
fn board(x: &str, extra: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (footprint "JUMPER" (layer "F.Cu") (at 10 10)
    (property "Reference" "U1")
    (pad "1" smd custom (at 0 0) (size 0.3 0.3) (layers "F.Cu") (net 1 "A")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.2) (xy 3 -0.2) (xy 3 0.2) (xy 0 0.2)) (width 0) (fill yes)))))
  (footprint "DOT" (layer "F.Cu") (at 20 10)
    (property "Reference" "U2")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "A")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts"))
  (segment (start 20 10) (end {x} 10) (width 0.2) (layer "F.Cu") (net 1))
{extra}
)
"#
    )
}

fn check(name: &str, source: &str) -> String {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-drawn-reach-{name}"));
    let path: PathBuf = dir.join("board.kicad_pcb");
    std::fs::write(&path, source).expect("the fixture is writable");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .arg("check")
        .arg(&path)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(
        !said.contains("cypcb::"),
        "the fixture has to read without an error:\n{said}"
    );
    said
}

/// The rows that say a pin is not joined to its net.
fn cut_off(said: &str) -> Vec<&str> {
    said.lines()
        .filter(|line| line.contains("no copper reaches") || line.contains("is in pieces"))
        .collect()
}

#[test]
fn a_track_that_ends_on_the_drawn_copper_reaches_the_pin() {
    // The track ends at x 12.5, on the bar and 2.35mm from the anchor.
    let said = check("on-the-bar", &board("12.5", ""));
    assert!(cut_off(&said).is_empty(), "{said}");
}

#[test]
fn a_track_that_ends_short_of_the_drawn_copper_does_not() {
    // The control: the track ends at x 13.5, 0.4mm past the bar's end and its
    // copper 0.4mm from it.
    let said = check("short", &board("13.5", ""));
    let rows = cut_off(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("U1.1"), "{said}");
}

#[test]
fn two_pads_of_one_net_are_joined_by_their_drawn_copper() {
    // A second jumper on `A`, its part and its pad turned 180 degrees, so its
    // bar runs left from 16 and overlaps the first by 0.1mm; the track runs
    // from `U2` to the second anchor only.
    let other = r#"  (footprint "JUMPER" (layer "F.Cu") (at 15.9 10 180)
    (property "Reference" "U3")
    (pad "1" smd custom (at 0 0 180) (size 0.3 0.3) (layers "F.Cu") (net 1 "A")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.2) (xy 3 -0.2) (xy 3 0.2) (xy 0 0.2)) (width 0) (fill yes)))))"#;
    let said = check("two-bars", &board("15.9", other));
    assert!(cut_off(&said).is_empty(), "{said}");
}

#[test]
fn a_pour_that_covers_only_the_drawn_copper_reaches_the_pin() {
    // A pour on `A` over the bar's far end and nowhere near the anchor; the
    // track from `U2` ends inside it.
    let pour = r#"  (zone (net 1) (net_name "A") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads yes (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 12 9) (xy 15 9) (xy 15 11) (xy 12 11))))"#;
    let said = check("pour", &board("14", pour));
    assert!(cut_off(&said).is_empty(), "{said}");
    // The control: the same pour moved 0.5mm past the bar's end.
    let away = pour.replace(
        "(xy 12 9) (xy 15 9) (xy 15 11) (xy 12 11)",
        "(xy 13.5 9) (xy 15 9) (xy 15 11) (xy 13.5 11)",
    );
    let said = check("pour-away", &board("14", &away));
    assert_eq!(cut_off(&said).len(), 1, "{said}");
}

#[test]
fn a_track_left_on_the_drawn_copper_reaches_the_pin_and_not_the_other() {
    // The track starts on the bar and stops at x 16, 3.5mm short of `U2`: the
    // net is in two pieces, and `U1.1` is reached by its piece.
    let source = board("12.5", "").replace("(segment (start 20 10)", "(segment (start 16 10)");
    let said = check("left-on-the-bar", &source);
    assert!(!cut_off(&said).is_empty(), "{said}");
    assert!(
        !said
            .lines()
            .any(|line| line.contains("U1.1 is on a net that no copper reaches")),
        "{said}"
    );
}

#[test]
fn a_pour_left_on_the_drawn_copper_reaches_the_pin() {
    // A pour on `A` over the bar's far end, and the track from `U2` stopped at
    // 17, short of it: the pour reaches `U1.1` and nothing joins it to `U2`.
    let pour = r#"  (zone (net 1) (net_name "A") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads yes (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 12 9) (xy 15 9) (xy 15 11) (xy 12 11))))"#;
    let said = check("pour-left", &board("17", pour));
    assert!(!cut_off(&said).is_empty(), "{said}");
    assert!(
        !said
            .lines()
            .any(|line| line.contains("U1.1 is on a net that no copper reaches")),
        "{said}"
    );
}
