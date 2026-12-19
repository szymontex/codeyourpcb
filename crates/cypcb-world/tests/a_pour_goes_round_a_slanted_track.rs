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

/// One part whose only pad is `footprint`'s, turned by `degrees`.
fn with_part(footprint: &str, degrees: f64) -> BoardWorld {
    let mut world = empty();
    let net = world.intern_net("SIG");
    let mut nets = NetConnections::new();
    nets.add(PinConnection::new("1", net));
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
    let gnd = world.intern_net("GND");
    let library = FootprintLibrary::new();
    let bounds = Rect::new(p(5.0, 5.0), p(35.0, 25.0));
    let mut zone = Zone::copper_pour_for_net(bounds, Layer::TopCopper.to_copper_mask(), gnd);
    zone.bounds = bounds;
    let ring = |r: &Rect| {
        let (a, b) = (r.min, r.max);
        vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)]
    };
    let options = PourOptions::default();
    let top = Layer::TopCopper;
    let filled = fill_zone(world, &library, top, &zone, None, &options);
    let mut square: Vec<Vec<Point>> = filled.pieces.iter().map(ring).collect();
    square.extend(filled.shapes);
    let outline = ZoneOutline::new(ring(&bounds)).expect("a rectangle");
    let drawn = fill_outlined_zone(world, &library, top, &zone, &outline, &options);
    [square, drawn.shapes]
}

/// What the pour lost, in square millimetres.
fn lost(plane: &[Vec<Point>]) -> f64 {
    let left: i128 = plane.iter().map(|piece| twice_area(piece)).sum();
    30.0 * 20.0 - left as f64 / 2e12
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
        let strip = (long + reach) * reach;
        for plane in planes(&mut world) {
            let lost = lost(&plane);
            assert!(
                (lost - strip).abs() < 0.001 * strip,
                "{lost} mm2 lost to a strip of {strip} mm2"
            );
            // And none of what is left is nearer than the clearance, to a
            // nanometre of rounding.
            let keep = Nm(Nm::from_mm(WIDTH / 2.0).0 + gap.0 - 1);
            for piece in &plane {
                assert!(!comes_within(piece, from, to, keep), "{piece:?}");
            }
        }
    }
}

#[test]
fn a_straight_track_still_takes_its_box() {
    let reach = WIDTH + 2.0 * PourOptions::default().clearance.to_mm();
    let mut world = with_track(p(10.0, 15.0), p(22.0, 15.0));
    for plane in planes(&mut world) {
        assert!((lost(&plane) - (12.0 + reach) * reach).abs() < 1e-6);
        assert!(plane.iter().all(|piece| piece.len() == 4), "rectangles");
    }
}

/// The land of a part turned by 45 degrees is the land it was, turned.
#[test]
fn a_turned_pad_takes_what_it_takes_unturned() {
    let taken = |degrees: f64| planes(&mut with_part("0402", degrees)).map(|plane| lost(&plane));
    let straight = taken(0.0);
    for degrees in [30.0, 45.0, 135.0] {
        for (turned, straight) in taken(degrees).iter().zip(straight) {
            assert!(
                (turned - straight).abs() < 0.001 * straight,
                "{turned} mm2 at {degrees} degrees, {straight} mm2 at none"
            );
        }
    }
}

/// A round land is the same however its part is turned. Its box, turned by 45
/// degrees and boxed again, was 1.41 times as wide. Turned, the boxes round two
/// pins of a header run into each other, so less is taken and never more.
#[test]
fn a_round_pad_takes_no_more_when_its_part_is_turned() {
    let taken = |degrees: f64| planes(&mut with_part("PIN-HDR-1x2", degrees)).map(|p| lost(&p));
    for (turned, straight) in taken(45.0).iter().zip(taken(0.0)) {
        assert!(straight > 1.0, "the pins are in the pour: {straight}");
        assert!(
            *turned <= straight && *turned > 0.8 * straight,
            "{turned} mm2 turned, {straight} mm2 not"
        );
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
