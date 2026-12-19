//! A track arc whose three points make no arc is the straight track it looks like.
//!
//! `cargo test -p cypcb-kicad --test a_flat_arc_is_a_straight_track`
//!
//! `issue22475`, a board of KiCad's own tests, has 52 arcs with the middle point
//! a few micrometres off the line and past one of the ends. Read by the book
//! each was the long way round a circle of 35mm, and the board had 143 shorts.
//! KiCad draws them by how far the middle point stands off the chord, which is a
//! straight track. Three points exactly in a line were dropped without a word:
//! 10 tracks on the boards at hand.

use cypcb_core::Point;
use cypcb_world::components::trace::{Curve, Trace};

/// The points of the one track a board with this arc comes in with, and
/// whether it is remembered as a curve.
fn track(start: (f64, f64), mid: (f64, f64), end: (f64, f64), net: u8) -> (Vec<Point>, bool) {
    let text = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (gr_rect (start 0 0) (end 100 100) (layer "Edge.Cuts") (width 0.05))
  (arc (start {} {}) (mid {} {}) (end {} {}) (width 0.45) (layer "F.Cu") (net {net})))"#,
        start.0, start.1, mid.0, mid.1, end.0, end.1
    );
    let mut world = cypcb_kicad::parse_kicad_pcb_str(&text)
        .expect("the board reads")
        .world;
    let ecs = world.ecs_mut();
    let mut query = ecs.query::<(&Trace, Option<&Curve>)>();
    let found: Vec<_> = query.iter(ecs).collect();
    let [(trace, curve)] = found[..] else {
        panic!("{} tracks, not one", found.len());
    };
    assert_eq!(trace.net_id.is_some(), net == 1);
    let points = std::iter::once(trace.segments[0].start)
        .chain(trace.segments.iter().map(|segment| segment.end))
        .collect();
    (points, curve.is_some())
}

/// Where a point of the file is on the board.
fn on_board(at: (f64, f64)) -> Point {
    Point::from_mm(at.0, 100.0 - at.1)
}

#[test]
fn a_middle_point_just_past_an_end_does_not_send_the_track_round_a_circle() {
    // The first such arc of the file, moved onto this board: 3.4um off the
    // line, 0.18mm past the end.
    let (start, mid, end) = (
        (20.303788, 46.155611),
        (18.981194, 45.833682),
        (19.153612, 45.872628),
    );
    for net in [1, 0] {
        for (from, to) in [(start, end), (end, start)] {
            let (points, curved) = track(from, mid, to, net);
            assert_eq!(points, [on_board(from), on_board(to)]);
            assert!(!curved);
        }
    }
}

#[test]
fn three_points_in_a_line_are_a_track_and_not_nothing() {
    for mid in [(15.0, 20.0), (25.0, 20.0)] {
        let (points, curved) = track((10.0, 20.0), mid, (20.0, 20.0), 1);
        assert_eq!(points, [on_board((10.0, 20.0)), on_board((20.0, 20.0))]);
        assert!(!curved);
    }
}

#[test]
fn an_arc_stays_an_arc() {
    // A shallow one with its middle between the ends, and one that goes nearly
    // all the way round, with its middle far off the chord.
    for (start, mid, end) in [
        ((10.0, 20.0), (15.0, 20.05), (20.0, 20.0)),
        ((50.0, 40.0), (50.5, 60.0), (51.0, 40.0)),
    ] {
        let (points, curved) = track(start, mid, end, 1);
        assert!(points.len() > 2, "{points:?}");
        assert!(curved);
    }
}
