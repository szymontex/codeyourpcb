//! A pour goes round copper at a slant as that copper stands, not round its box.
//!
//! `cargo test -p cypcb-world --test a_pour_goes_round_a_slanted_track`
//!
//! The box of a track at 45 degrees is a square as long as the track is. A pour
//! cut by that box lost the whole square, on the screen, in `check` and in the
//! Gerber, and a plane crossed by a few such tracks fell into pieces that the
//! board of no other tool has.

use cypcb_core::pour::PourOptions;
use cypcb_core::pour_shape::{comes_within, convex_contains, twice_area};
use cypcb_core::{Nm, Point, Rect};
use cypcb_world::components::trace::{Trace, TraceSegment, TraceSource};
use cypcb_world::components::zone::{Zone, ZoneOutline};
use cypcb_world::components::{
    FootprintRef, Layer, NetConnections, PinConnection, Position, RefDes, Rotation, Value,
};
use cypcb_world::copper::{fill_outlined_zone, fill_zone};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::BoardWorld;

const WIDTH: f64 = 0.2;

fn p(x: f64, y: f64) -> Point {
    Point::from_mm(x, y)
}

fn empty() -> BoardWorld {
    let mut world = BoardWorld::new();
    world.set_board("b".to_string(), (Nm::from_mm(40.0), Nm::from_mm(30.0)), 2);
    world
}

fn with_track(from: Point, to: Point) -> BoardWorld {
    let mut world = empty();
    let net = world.intern_net("SIG");
    world.ecs_mut().spawn(Trace {
        segments: vec![TraceSegment::new(from, to)],
        width: Nm::from_mm(WIDTH),
        layer: Layer::TopCopper,
        net_id: Some(net),
        locked: false,
        source: TraceSource::Manual,
    });
    world
}

/// One part on the net of another than the pour, turned by `degrees`.
fn with_part(footprint: &str, degrees: f64) -> BoardWorld {
    with_part_on("SIG", footprint, degrees)
}

/// The same with both of its pins on `net`.
fn with_part_on(net: &str, footprint: &str, degrees: f64) -> BoardWorld {
    let mut world = empty();
    let net = world.intern_net(net);
    let mut nets = NetConnections::new();
    nets.add(PinConnection::new("1", net));
    nets.add(PinConnection::new("2", net));
    world.spawn_component(
        RefDes::new("U1"),
        Value::new("x"),
        Position::from_mm(20.0, 15.0),
        Rotation::from_degrees(degrees),
        FootprintRef::new(footprint),
        nets,
    );
    world
}

/// The plane a GND pour over 30 x 20 mm becomes, as convex pieces: drawn as a
/// rectangle, and as the ring of the same rectangle.
fn planes(world: &mut BoardWorld) -> [Vec<Vec<Point>>; 2] {
    planes_by(world, &PourOptions::default())
}

fn planes_by(world: &mut BoardWorld, options: &PourOptions) -> [Vec<Vec<Point>>; 2] {
    let gnd = world.intern_net("GND");
    let library = FootprintLibrary::new();
    let bounds = Rect::new(p(5.0, 5.0), p(35.0, 25.0));
    let mut zone = Zone::copper_pour_for_net(bounds, Layer::TopCopper.to_copper_mask(), gnd);
    zone.bounds = bounds;
    let ring = |r: &Rect| {
        let (a, b) = (r.min, r.max);
        vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)]
    };
    let top = Layer::TopCopper;
    let filled = fill_zone(world, &library, top, &zone, None, options);
    let mut square: Vec<Vec<Point>> = filled.pieces.iter().map(ring).collect();
    square.extend(filled.shapes);
    let outline = ZoneOutline::new(ring(&bounds)).expect("a rectangle");
    let drawn = fill_outlined_zone(world, &library, top, &zone, &outline, options);
    [square, drawn.shapes]
}

/// What the pour lost, in square millimetres.
fn lost(plane: &[Vec<Point>]) -> f64 {
    let left: i128 = plane.iter().map(|piece| twice_area(piece)).sum();
    30.0 * 20.0 - left as f64 / 2e12
}

/// That a track `long` mm from end to end takes from a pour that stays `reach`
/// / 2 from its middle line a strip with round ends: never less, and no more
/// than ends drawn 0.02 mm too wide.
fn assert_a_strip(lost: f64, long: f64, reach: f64) {
    let strip = |end: f64| long * reach + std::f64::consts::PI / 4.0 * end * end;
    let (least, most) = (strip(reach), strip(reach + 0.04));
    assert!(
        (least..most).contains(&lost),
        "{lost} mm2 lost to a strip of {least} to {most} mm2"
    );
}

#[test]
fn a_track_at_a_slant_takes_a_strip_and_not_its_box() {
    let gap = PourOptions::default().clearance;
    for (from, to) in [
        (p(10.0, 8.0), p(22.0, 20.0)),
        (p(22.0, 8.0), p(10.0, 20.0)),
        (p(10.0, 10.0), p(30.0, 13.0)),
    ] {
        let mut world = with_track(from, to);
        let long = (to.x.to_mm() - from.x.to_mm()).hypot(to.y.to_mm() - from.y.to_mm());
        let reach = WIDTH + 2.0 * gap.to_mm();
        for plane in planes(&mut world) {
            assert_a_strip(lost(&plane), long, reach);
            // And none of what is left is nearer than the clearance, to a
            // nanometre of rounding.
            let keep = Nm(Nm::from_mm(WIDTH / 2.0).0 + gap.0 - 1);
            for piece in &plane {
                assert!(!comes_within(piece, from, to, keep), "{piece:?}");
            }
        }
    }
}

/// A track ends round at the end of its line, as it is drawn and as it is made.
/// Two tracks that end beside each other leave a way between them that the
/// square corners of their boxes would close.
#[test]
fn a_straight_track_ends_round() {
    let gap = PourOptions::default().clearance;
    let reach = WIDTH + 2.0 * gap.to_mm();
    let (from, to) = (p(10.0, 15.0), p(22.0, 15.0));
    let mut world = with_track(from, to);
    for plane in planes(&mut world) {
        assert_a_strip(lost(&plane), 12.0, reach);
        let on = |x: f64, y: f64| plane.iter().any(|piece| convex_contains(piece, p(x, y)));
        // The corner of its box, at 0.95 of the way out to either side, and the
        // same distance straight on from its end.
        let out = 0.95 * reach / 2.0;
        for (x, side) in [(10.0 - out, -out), (22.0 + out, out)] {
            assert!(on(x, 15.0 + side), "the corner is copper");
            assert!(!on(x, 15.0), "the end is round and not cut short");
        }
    }
}

/// That two holes are one hole turned: the sides of the round corners stand by
/// the axes of the board and not by the land, so an edge of it may lie up to
/// 0.02 mm further out when it is turned. A hole has no shorter edge round it
/// than a round one of its area.
fn assert_the_same(turned: f64, straight: f64) {
    let round = 2.0 * (std::f64::consts::PI * straight).sqrt();
    assert!(
        (turned - straight).abs() < 0.02 * round,
        "{turned} mm2 turned, {straight} mm2 not"
    );
}

/// The land of a part turned by 45 degrees is the land it was, turned.
#[test]
fn a_turned_pad_takes_what_it_takes_unturned() {
    let taken = |degrees: f64| planes(&mut with_part("0402", degrees)).map(|plane| lost(&plane));
    let straight = taken(0.0);
    for degrees in [30.0, 45.0, 135.0] {
        for (turned, straight) in taken(degrees).iter().zip(straight) {
            assert_the_same(*turned, straight);
        }
    }
}

/// A round land is the same however its part is turned. Its box, turned by 45
/// degrees and boxed again, was 1.41 times as wide.
#[test]
fn a_round_pad_takes_the_same_when_its_part_is_turned() {
    let taken = |degrees: f64| planes(&mut with_part("PIN-HDR-1x2", degrees)).map(|p| lost(&p));
    for (turned, straight) in taken(45.0).iter().zip(taken(0.0)) {
        assert!(straight > 1.0, "the pins are in the pour: {straight}");
        assert_the_same(*turned, straight);
    }
}

/// The middle of the box of a slanted track, off the track, is copper again.
#[test]
fn the_corner_of_the_box_is_copper() {
    let mut world = with_track(p(10.0, 8.0), p(22.0, 20.0));
    for plane in planes(&mut world) {
        let on = |at: Point| plane.iter().any(|piece| convex_contains(piece, at));
        assert!(on(p(20.0, 10.0)) && on(p(12.0, 18.0)));
        assert!(!on(p(16.0, 14.0)), "on the track itself");
    }
}

/// The gap round a pad of the pour's own net is as round as the pad. At one
/// width for both gaps it is the hole the same pad leaves on another net.
#[test]
fn the_gap_round_a_round_pad_of_the_pour_is_round() {
    let options = PourOptions {
        clearance: Nm::from_mm(0.3),
        thermal_gap: Nm::from_mm(0.3),
        ..PourOptions::default()
    };
    let taken = |net| {
        let mut world = with_part_on(net, "PIN-HDR-1x2", 0.0);
        planes_by(&mut world, &options).map(|plane| lost(&plane))
    };
    for (own, foreign) in taken("GND").iter().zip(taken("SIG")) {
        assert!(foreign > 1.0, "the pins are in the pour: {foreign}");
        assert!((own - foreign).abs() < 1e-3, "{own} mm2, {foreign} mm2");
    }
}
