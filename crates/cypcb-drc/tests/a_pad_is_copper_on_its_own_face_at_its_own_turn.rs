//! A pad is copper on its own face, at the angle it is turned to.
//!
//! `cargo test -p cypcb-drc --test a_pad_is_copper_on_its_own_face_at_its_own_turn`
//!
//! Two parts back to back read as shorted at 0.00mm, because two parts' pads
//! were paired without asking whether they share a layer, and their
//! courtyards read as overlapping through the board. A pad turned off the axes
//! was measured as the box around it, so a track running 0.375mm beside a pad
//! at 45 degrees read as touching it. KiCad's StickHub demo, whose processor
//! stands at 45 degrees, read 192 contacts at 0.00mm.

use cypcb_core::{Nm, Point};
use cypcb_drc::{run_drc, Preset, PresetRules, ViolationKind};
use cypcb_world::components::trace::{Trace, TraceSegment, TraceSource};
use cypcb_world::components::{
    FootprintRef, Layer, NetConnections, PadShape, PinConnection, Position, RefDes, Rotation, Side,
    Value,
};
use cypcb_world::footprint::{mirrored_to_bottom, Footprint, FootprintLibrary, PadDef};
use cypcb_world::BoardWorld;

const AT: (f64, f64) = (20.0, 20.0);

/// A board with the one-pad footprint `bar` on either face: 4mm by 0.3mm.
fn board(shape: PadShape) -> BoardWorld {
    let mut world = BoardWorld::new();
    world.set_board("t".to_string(), (Nm::from_mm(40.0), Nm::from_mm(40.0)), 2);
    let mut library = FootprintLibrary::new();
    let base = library
        .get("0402")
        .expect("the library has an 0402")
        .clone();
    let bar = Footprint {
        placement_origin: None,
        name: "bar".to_string(),
        pads: vec![PadDef {
            hole_offset: None,
            number: "1".to_string(),
            shape,
            position: Point::ORIGIN,
            size: (Nm::from_mm(4.0), Nm::from_mm(0.3)),
            drill: None,
            slot: None,
            layers: vec![Layer::TopCopper],
            mask_margin: None,
            paste: Default::default(),
            clearance: None,
            drawn: Vec::new(),
            rotation: Rotation::ZERO,
        }],
        ..base
    }
    .with_courtyard_holding_its_pads();
    let mut under = mirrored_to_bottom(&bar);
    under.name = "bar-under".to_string();
    library.register_design(bar);
    library.register_design(under);
    world.set_footprints(library);
    world
}

fn part(world: &mut BoardWorld, name: &str, side: Side, at: (f64, f64), degrees: f64) {
    let net = world.intern_net(name);
    let mut nets = NetConnections::new();
    nets.add(PinConnection::new("1", net));
    let footprint = match side {
        Side::Top => "bar",
        Side::Bottom => "bar-under",
    };
    let entity = world.spawn_component(
        RefDes::new(name),
        Value::new("x"),
        Position::from_mm(at.0, at.1),
        Rotation::from_degrees(degrees),
        FootprintRef::new(footprint),
        nets,
    );
    world.ecs_mut().entity_mut(entity).insert(side);
}

/// A track 0.15mm wide and 4mm long, beside a pad turned `degrees` at `AT`:
/// its centreline `off` from the pad's and parallel to it.
fn track_beside(world: &mut BoardWorld, degrees: f64, off: f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let place = |x: f64, y: f64| Point::from_mm(AT.0 + x * cos - y * sin, AT.1 + x * sin + y * cos);
    let net_id = world.intern_net("TRACK");
    world.ecs_mut().spawn(Trace {
        segments: vec![TraceSegment::new(place(-2.0, off), place(2.0, off))],
        width: Nm::from_mm(0.15),
        layer: Layer::TopCopper,
        net_id: Some(net_id),
        locked: false,
        source: TraceSource::Manual,
    });
}

/// The gaps the rule of `kind` reports, in mm.
fn gaps(world: &mut BoardWorld, kind: ViolationKind) -> Vec<f64> {
    let library = world.footprints().clone();
    world.rebuild_spatial_index_from_library(&library);
    run_drc(world, &Preset::JlcpcbStandard2Layer.rules())
        .violations
        .into_iter()
        .filter(|violation| violation.kind == kind)
        .map(|violation| violation.actual.map_or(0.0, |gap| gap.to_mm()))
        .collect()
}

#[test]
fn two_parts_back_to_back_do_not_touch() {
    for (under, expected) in [(Side::Bottom, 0), (Side::Top, 1)] {
        let mut world = board(PadShape::Rect);
        part(&mut world, "U1", Side::Top, AT, 0.0);
        part(&mut world, "U2", under, AT, 0.0);
        assert_eq!(
            gaps(&mut world, ViolationKind::Clearance).len(),
            expected,
            "copper, U2 on {under:?}"
        );
        assert_eq!(
            gaps(&mut world, ViolationKind::CourtyardClearance).len(),
            expected,
            "courtyards, U2 on {under:?}"
        );
    }
}

#[test]
fn a_track_beside_a_turned_pad_is_as_far_from_it_as_it_is() {
    for shape in [PadShape::Rect, PadShape::Oblong] {
        for degrees in [0.0, 30.0, 45.0, 90.0, 135.0, -135.0] {
            // 0.6 less half the pad and half the track is 0.375.
            let mut clear = board(shape);
            part(&mut clear, "U1", Side::Top, AT, degrees);
            track_beside(&mut clear, degrees, 0.6);
            assert_eq!(
                gaps(&mut clear, ViolationKind::Clearance),
                Vec::<f64>::new(),
                "{shape:?} at {degrees}"
            );
            // 0.3 less the same is 0.075, under the fab's 0.127.
            let mut near = board(shape);
            part(&mut near, "U1", Side::Top, AT, degrees);
            track_beside(&mut near, degrees, 0.3);
            let found = gaps(&mut near, ViolationKind::Clearance);
            assert_eq!(found.len(), 1, "{shape:?} at {degrees}");
            assert!(
                (found[0] - 0.075).abs() < 1e-5,
                "{shape:?} at {degrees}: {found:?}"
            );
        }
    }
}

#[test]
fn two_turned_pads_are_as_far_apart_as_they_are() {
    for degrees in [0.0, 30.0, 45.0, -135.0] {
        let (sin, cos) = f64::to_radians(degrees).sin_cos();
        // Side by side, the second moved across both.
        for (across, expected) in [(0.6, None), (0.4, Some(0.1)), (0.2, Some(0.0))] {
            let mut world = board(PadShape::Rect);
            part(&mut world, "U1", Side::Top, AT, degrees);
            let beside = (AT.0 - across * sin, AT.1 + across * cos);
            part(&mut world, "U2", Side::Top, beside, degrees);
            let found = gaps(&mut world, ViolationKind::Clearance);
            match expected {
                None => assert!(found.is_empty(), "{across} at {degrees}: {found:?}"),
                Some(gap) => assert!(
                    found.len() == 1 && (found[0] - gap).abs() < 1e-5,
                    "{across} at {degrees}: {found:?}"
                ),
            }
        }
    }
}

#[test]
fn a_turned_pad_across_another_touches_it() {
    let mut world = board(PadShape::Rect);
    part(&mut world, "U1", Side::Top, AT, 45.0);
    part(&mut world, "U2", Side::Top, AT, -45.0);
    assert_eq!(gaps(&mut world, ViolationKind::Clearance), vec![0.0]);
}
