//! Two pours over the same ground: the one of higher priority keeps it.
//!
//! `cargo test -p cypcb-world --test a_pour_gives_way_to_a_higher_one`
//!
//! A supply island drawn inside a ground plane is two pours over the same
//! copper. KiCad settles it by the zone's priority, the reader dropped the
//! number, and both pours were filled over the whole overlap: a short in the
//! Gerber of a board that has none.

use cypcb_core::pour::PourOptions;
use cypcb_core::pour_shape::{convex_contains, twice_area};
use cypcb_core::{Nm, Point, Rect};
use cypcb_world::components::{Layer, PourPriority, Zone, ZoneOutline};
use cypcb_world::copper::{fill_outlined_zone, fill_zone, given_up, FilledPour};
use cypcb_world::dsl::board_as_dsl;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{sync_ast_to_world, BoardWorld};

/// A ground plane over the board and a supply island inside it.
fn design(ground: &str, island: &str) -> String {
    format!(
        "version 1\n\nboard b {{\n    size 40mm x 30mm\n    layers 2\n}}\n\nnet GND {{\n}}\n\n\
         net VCC {{\n}}\n\nzone GND {{\n    bounds 1mm, 1mm to 39mm, 29mm\n    layer bottom\n    \
         net GND\n{ground}}}\n\nzone VCC {{\n    bounds 10mm, 10mm to 20mm, 20mm\n    \
         layer bottom\n    net VCC\n{island}}}\n"
    )
}

fn load(source: &str) -> (BoardWorld, FootprintLibrary) {
    let parsed = cypcb_parser::parse(source);
    assert!(parsed.errors.is_empty(), "parse: {:?}", parsed.errors);
    let mut world = BoardWorld::new();
    let mut library = FootprintLibrary::new();
    let result = sync_ast_to_world(&parsed.value, source, &mut world, &mut library);
    assert!(result.errors.is_empty(), "sync: {:?}", result.errors);
    (world, library)
}

const OPTIONS: PourOptions = PourOptions {
    clearance: Nm(300_000),
    edge_clearance: Nm(300_000),
    thermal_gap: Nm(254_000),
    spoke_width: Nm(254_000),
};

/// The copper of the pour on this net, on the bottom.
fn filled(world: &mut BoardWorld, library: &FootprintLibrary, net: &str) -> FilledPour {
    let net = world.intern_net(net);
    let (_, zone, outline) = world
        .all_zones()
        .into_iter()
        .find(|(_, zone, _)| zone.net == Some(net))
        .expect("the board states the pour");
    let layer = Layer::BottomCopper;
    match outline {
        Some(ring) => fill_outlined_zone(world, library, layer, &zone, &ring, &OPTIONS),
        None => fill_zone(world, library, layer, &zone, None, &OPTIONS),
    }
}

/// Square millimetres of copper. The pieces of one fill do not overlap.
fn area(pour: &FilledPour) -> f64 {
    let boxes: f64 = pour
        .pieces
        .iter()
        .map(|r| (r.max.x.to_mm() - r.min.x.to_mm()) * (r.max.y.to_mm() - r.min.y.to_mm()))
        .sum();
    let shapes: f64 = pour
        .shapes
        .iter()
        .map(|shape| twice_area(shape).abs() as f64 / 2e12)
        .sum();
    boxes + shapes
}

fn has_copper(pour: &FilledPour, x: f64, y: f64) -> bool {
    let at = Point::from_mm(x, y);
    pour.pieces.iter().any(|r| r.contains(at))
        || pour.shapes.iter().any(|shape| convex_contains(shape, at))
}

#[test]
fn the_lower_pour_stops_the_clearance_short_of_the_higher_one() {
    // The plane is 38 by 28 and the island 10 by 10, grown by 0.3 a side.
    let (whole, hole, island) = (38.0 * 28.0, 10.6 * 10.6, 100.0);
    for (ground, supply, expected) in [
        ("", "    priority 1\n", (whole - hole, island)),
        (
            "    priority 3\n",
            "    priority 7\n",
            (whole - hole, island),
        ),
        // The island is wholly inside the plane, so a higher plane takes it all.
        ("    priority 1\n", "", (whole, 0.0)),
        // Nobody has decided, and neither gives way.
        ("", "", (whole, island)),
        ("    priority 2\n", "    priority 2\n", (whole, island)),
    ] {
        let (mut world, library) = load(&design(ground, supply));
        let found = (
            area(&filled(&mut world, &library, "GND")),
            area(&filled(&mut world, &library, "VCC")),
        );
        assert!(
            (found.0 - expected.0).abs() < 1e-3 && (found.1 - expected.1).abs() < 1e-3,
            "GND {ground:?} VCC {supply:?}: {found:?}, expected {expected:?}"
        );
    }
}

#[test]
fn pours_of_one_net_or_of_no_layer_in_common_leave_each_other_alone() {
    let whole = 38.0 * 28.0;
    let same_net = design("", "    priority 1\n").replace("net VCC\n", "net GND\n");
    let other_side = design("", "    priority 1\n")
        .replacen("layer bottom", "layer top", 2)
        .replacen("layer top", "layer bottom", 1);
    for source in [same_net, other_side] {
        let (mut world, library) = load(&source);
        let found = area(&filled(&mut world, &library, "GND"));
        assert!((found - whole).abs() < 1e-3, "{found} in {source}");
    }
}

#[test]
fn a_pour_drawn_as_a_ring_gives_way_and_is_given_way_to_as_the_ring() {
    let (mut world, library) = load(
        "version 1\n\nboard b {\n    size 40mm x 30mm\n    layers 2\n}\n\nnet GND {\n}\n\nnet VCC {\n}\n",
    );
    let (gnd, vcc) = (world.intern_net("GND"), world.intern_net("VCC"));
    let ring = |corners: &[(f64, f64)]| {
        ZoneOutline::new(
            corners
                .iter()
                .map(|(x, y)| Point::from_mm(*x, *y))
                .collect(),
        )
        .expect("a ring")
    };
    let pour = |net| Zone::copper_pour_for_net(Rect::new(Point::ORIGIN, Point::ORIGIN), 0b10, net);
    // A plane with a slanted corner, and a triangle in it whose long side runs
    // from (20, 10) to (10, 20).
    world.spawn_outlined_zone(
        pour(gnd),
        ring(&[
            (1.0, 1.0),
            (39.0, 1.0),
            (39.0, 20.0),
            (30.0, 29.0),
            (1.0, 29.0),
        ]),
    );
    let triangle =
        world.spawn_outlined_zone(pour(vcc), ring(&[(10.0, 10.0), (20.0, 10.0), (10.0, 20.0)]));
    world.ecs_mut().entity_mut(triangle).insert(PourPriority(1));

    let supply = filled(&mut world, &library, "VCC");
    assert!((area(&supply) - 50.0).abs() < 1e-3, "{}", area(&supply));

    let ground = filled(&mut world, &library, "GND");
    // Off the middle of the long side, (15, 15), along the diagonal.
    let off = |gap: f64| 15.0 + gap / std::f64::consts::SQRT_2;
    assert!(!has_copper(&ground, off(0.29), off(0.29)), "0.29mm away");
    assert!(has_copper(&ground, off(0.31), off(0.31)), "0.31mm away");
    // In the triangle's box and outside the triangle.
    assert!(has_copper(&ground, 18.0, 18.0));
    assert!(!has_copper(&ground, 12.0, 12.0));
}

#[test]
fn a_pour_keeps_a_place_on_the_layers_nobody_took() {
    let source = design("", "    priority 1\n").replacen("layer bottom", "layer all", 1);
    let (mut world, _) = load(&source);
    let gnd = world.intern_net("GND");
    let (_, plane) = world
        .zones()
        .into_iter()
        .find(|(_, zone)| zone.net == Some(gnd))
        .expect("the plane");
    let given = given_up(&mut world, &plane, None, Nm::ZERO);
    let inside = Point::from_mm(15.0, 15.0);
    assert!(given.keeps(0b01, inside), "the top is the plane's");
    assert!(!given.keeps(0b10, inside), "the bottom is the island's");
    assert!(given.keeps(0b11, inside), "a drilled pad meets the top");
    assert!(given.keeps(0b10, Point::from_mm(5.0, 5.0)));
    // A two-layer board has no third layer to keep anything on.
    assert!(!given.keeps(0b10 | 0b100, inside));
}

#[test]
fn the_priority_survives_being_written_down() {
    let source = design("", "    priority 12\n");
    let (mut world, _) = load(&source);
    let written = board_as_dsl(&mut world);
    assert_eq!(written.matches("priority").count(), 1, "{written}");
    let (mut again, _) = load(&written);
    let mut query = again.ecs_mut().query::<(&Zone, &PourPriority)>();
    let found: Vec<(Option<String>, u32)> = query
        .iter(again.ecs())
        .map(|(zone, priority)| (zone.name.clone(), priority.0))
        .collect();
    assert_eq!(found, vec![(Some("VCC".to_string()), 12)]);
}

#[test]
fn a_priority_is_a_whole_number() {
    for wrong in ["1.5", "high", "-1", "5000000000"] {
        let source = design("", &format!("    priority {wrong}\n"));
        assert!(
            !cypcb_parser::parse(&source).errors.is_empty(),
            "priority {wrong} is refused"
        );
    }
}
