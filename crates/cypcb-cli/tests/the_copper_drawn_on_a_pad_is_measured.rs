//! The copper drawn on a pad is copper the checker measures.
//!
//! `cargo test -p cypcb-cli --test the_copper_drawn_on_a_pad_is_measured`
//!
//! KiCad's `custom` pad is an anchor with copper drawn on it:
//! `(primitives (gr_poly ...) (gr_arc ...) ...)`. Until 2026-12-22 the reader
//! kept the anchor alone, and `check` measured a 0.3mm square where the fab
//! etches a solder jumper. 16 of the 132 KiCad boards the checker is compared
//! on carry 154 such pads; on `pic_programmer` routed here KiCad 10.0.6 finds a
//! track 0.0965mm from the drawn copper of `JP1`, which `check` did not see.
//!
//! The board: `U1` at 10,10 with one custom pad on `A`, a 0.3mm square anchor
//! with a bar drawn from it 3mm to the right, 0.4mm high, on the pad's own
//! frame. What else is on the board is each test's.

use std::path::PathBuf;
use std::process::Command;

/// The board, the footprint turned `turn` degrees, and `extra` copper.
fn board(turn: &str, extra: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "T")
  (footprint "JUMPER" (layer "F.Cu") (at 10 10 {turn})
    (property "Reference" "U1")
    (pad "1" smd custom (at 0 0) (size 0.3 0.3) (layers "F.Cu") (net 1 "A")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.2) (xy 3 -0.2) (xy 3 0.2) (xy 0 0.2)) (width 0) (fill yes)))))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts"))
{extra}
)
"#
    )
}

fn check(name: &str, source: &str) -> String {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-drawn-pad-{name}"));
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

fn rows_at_u1(said: &str) -> Vec<&str> {
    said.lines()
        .filter(|line| line.contains("U1") && line.contains("Clearance violation"))
        .collect()
}

/// A track on `T` level with the bar's far end, 0.1mm of board above it:
/// 2.5mm from the anchor, so only the drawn copper is near.
const OVER_THE_BAR: &str =
    "  (segment (start 12 9.6) (end 13 9.6) (width 0.2) (layer \"F.Cu\") (net 2))";

#[test]
fn a_track_beside_the_drawn_copper_is_too_near_it() {
    let said = check("track", &board("0", OVER_THE_BAR));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("0.10mm actual"), "{said}");
}

#[test]
fn a_track_clear_of_the_drawn_copper_is_not() {
    let clear = "  (segment (start 12 9.3) (end 13 9.3) (width 0.2) (layer \"F.Cu\") (net 2))";
    let said = check("clear", &board("0", clear));
    assert!(rows_at_u1(&said).is_empty(), "{said}");
}

#[test]
fn a_via_of_another_net_on_the_drawn_copper_is_a_short() {
    let via = "  (via (at 12 10) (size 0.3) (drill 0.15) (layers \"F.Cu\" \"B.Cu\") (net 2))";
    let said = check("via", &board("0", via));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("0.00mm actual"), "{said}");
}

#[test]
fn the_drawn_copper_turns_with_its_pad() {
    // A pad that states no angle of its own stands on the board's axes
    // whatever its part does: KiCad 10.0.6 flashes the 16 drawn pads of
    // `J305` on `issue5093`, a part turned 180 degrees whose pads state none,
    // unturned. Turned with the part, the bar would run to the left.
    let right = "  (via (at 12 10) (size 0.3) (drill 0.15) (layers \"F.Cu\" \"B.Cu\") (net 2))";
    let left = "  (via (at 8 10) (size 0.3) (drill 0.15) (layers \"F.Cu\" \"B.Cu\") (net 2))";
    let said = check("unturned-right", &board("180", right));
    assert_eq!(rows_at_u1(&said).len(), 1, "{said}");
    let said = check("unturned-left", &board("180", left));
    assert!(rows_at_u1(&said).is_empty(), "{said}");

    // A pad that states its angle is turned by it, and the bar runs left.
    let turned =
        board("180", left).replace("(at 0 0) (size 0.3 0.3)", "(at 0 0 180) (size 0.3 0.3)");
    let said = check("turned-left", &turned);
    assert_eq!(rows_at_u1(&said).len(), 1, "{said}");
}

#[test]
fn a_teardrop_beside_the_drawn_copper_is_too_near_it() {
    // A teardrop is measured against a pad on its own path: a triangle of `T`
    // whose lower side is where the track's copper is above.
    let teardrop = r#"  (zone (net 2) (net_name "T") (layer "F.Cu") (hatch edge 0.5)
    (attr (teardrop (type padvia)))
    (polygon (pts (xy 12 9.7) (xy 13 9.7) (xy 12.5 9.2))))"#;
    let said = check("teardrop", &board("0", teardrop));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("0.10mm actual"), "{said}");
}

#[test]
fn drawn_copper_near_the_board_edge_is_too_near_it() {
    // The part moved right until the bar ends 0.1mm from the edge at x 30;
    // the anchor stays 2.95mm from it.
    let near_edge = board("0", "").replace("(at 10 10 0)", "(at 26.9 10 0)");
    let said = check("edge", &near_edge);
    let rows: Vec<&str> = said
        .lines()
        .filter(|line| line.contains("U1") && line.contains("edge"))
        .collect();
    assert_eq!(rows.len(), 1, "{said}");
    assert!(rows[0].contains("0.10mm"), "{said}");
}

#[test]
fn drawn_copper_near_the_drawn_copper_of_another_part_is_too_near_it() {
    // A second jumper on `T`, its part and its pad turned 180 degrees, so its
    // bar runs left from 16.1 and ends 0.1mm from the end of the first. Each
    // anchor is 2.95mm from the other's bar, so only the two bars are near,
    // whichever of the two parts the checker takes first.
    let other = r#"  (footprint "JUMPER" (layer "F.Cu") (at 16.1 10 180)
    (property "Reference" "U2")
    (pad "1" smd custom (at 0 0 180) (size 0.3 0.3) (layers "F.Cu") (net 2 "T")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.2) (xy 3 -0.2) (xy 3 0.2) (xy 0 0.2)) (width 0) (fill yes)))))"#;
    let said = check("two-bars", &board("0", other));
    let rows = rows_at_u1(&said);
    assert_eq!(rows.len(), 1, "{said}");
    assert!(
        rows[0].contains("U2") && rows[0].contains("0.10mm actual"),
        "{said}"
    );
}
