//! A routing that keeps its clearances, and leaves open what does not fit.
//!
//! `cargo test -p cypcb-autoroute --test no_copper_is_laid_too_near_another_net`
//!
//! Judged by the checker, not by the router: the board is routed, the copper is
//! put on it, and `run_drc` is asked what it finds.

use std::path::Path;

use cypcb_autoroute::variant::{
    default_variant_configs, generate_until_clean, generate_variants, VariantResult, KEEPS_CLEAR,
};
use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_core::{Nm, Point, Rect};
use cypcb_drc::presets::DesignRules;
use cypcb_drc::{preset_for_world, ruleset_for_world, run_drc, ViolationKind};
use cypcb_kicad::parse_kicad_pcb;
use cypcb_router::{apply_routes, RoutingResult, RoutingStatus};
use cypcb_rules::presets::RulesPreset;
use cypcb_rules::RoutingRuleSet;
use cypcb_world::components::zone::Zone;
use cypcb_world::components::{FootprintRef, Layer, NetConnections, PadShape, PinConnection};
use cypcb_world::footprint::{Footprint, FootprintLibrary, PadDef};
use cypcb_world::registry::NetConstraints;
use cypcb_world::{BoardWorld, NetId, Position, RefDes, Rotation, Value};

const JUDGED: [ViolationKind; 6] = [
    ViolationKind::Clearance,
    ViolationKind::EdgeClearance,
    ViolationKind::HoleToHole,
    ViolationKind::ViaDiameter,
    ViolationKind::UnroutedPin,
    ViolationKind::NetSplit,
];

/// Route once and say how often the checker finds each of `JUDGED` that it did
/// not find before: a pad can stand too near the edge in the file. What is open
/// is counted as it is.
fn routed(world: &mut BoardWorld, library: &FootprintLibrary) -> (RoutingResult, [usize; 6]) {
    world.set_footprints(library.clone());
    world.rebuild_spatial_index_from_library(library);
    let preset = preset_for_world(RulesPreset::JlcpcbStandard2Layer, world);
    let rules = ruleset_for_world(preset, world);
    let judge = DesignRules::from_constraints(&preset.constraints());
    let count = |world: &mut BoardWorld| {
        let found = run_drc(world, &judge).violations;
        JUDGED.map(|kind| found.iter().filter(|v| v.kind == kind).count())
    };
    let before = count(world);
    let result = route_board(world, library, &rules, &AutorouteConfig::one_run());
    apply_routes(world, &result);
    world.rebuild_spatial_index_from_library(library);
    let mut counts = count(world);
    for index in 0..4 {
        counts[index] -= before[index];
    }
    (result, counts)
}

#[test]
fn the_dense_fixtures_are_routed_whole() {
    for name in ["led_blink", "stm32_breakout", "qfp_fanout"] {
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/benchmark")
            .join(format!("{name}.kicad_pcb"));
        let board = parse_kicad_pcb(&file).expect("the fixture reads");
        let (mut world, library) = (board.world, board.library);
        let (result, counts) = routed(&mut world, &library);
        assert_eq!(result.status, RoutingStatus::Complete, "{name}");
        assert_eq!(counts, [0; 6], "{name}: {JUDGED:?}");
        assert!(!result.routes.is_empty(), "{name}");
    }
}

/// One pad a part, `(net, x, y)` in mm on the top of a 40 x 20 mm board.
fn pads(at: &[(Option<&str>, f64, f64)], layers: u8) -> (BoardWorld, FootprintLibrary) {
    let mut world = BoardWorld::new();
    let size = (Nm::from_mm(40.0), Nm::from_mm(20.0));
    world.set_board("t".to_string(), size, layers);
    let mut library = FootprintLibrary::new();
    let pad = PadDef {
        hole_offset: None,
        number: "1".into(),
        shape: PadShape::Rect,
        position: Point::ORIGIN,
        size: (Nm::from_mm(0.6), Nm::from_mm(0.6)),
        drill: None,
        slot: None,
        layers: vec![Layer::TopCopper],
        mask_margin: None,
        paste: Default::default(),
        clearance: None,
        drawn: Vec::new(),
        rotation: Rotation::ZERO,
    };
    let footprint = Footprint {
        placement_origin: None,
        name: "PAD1".into(),
        description: String::new(),
        bounds: Rect::new(Point::ORIGIN, Point::ORIGIN),
        courtyard: Rect::new(Point::ORIGIN, Point::ORIGIN),
        silk: Vec::new(),
        pads: vec![pad],
    }
    .with_courtyard_holding_its_pads();
    library.register(footprint);
    for (i, (net, x, y)) in at.iter().enumerate() {
        let mut connections = NetConnections::new();
        if let Some(net) = net {
            let net = world.intern_net(net);
            connections.add(PinConnection::new("1".to_string(), net));
        }
        world.spawn_component(
            RefDes::new(format!("J{}", i + 1)),
            Value::new(""),
            Position(Point::from_mm(*x, *y)),
            Rotation::ZERO,
            FootprintRef::new("PAD1"),
            connections,
        );
    }
    (world, library)
}

fn keepout(world: &mut BoardWorld, from: (f64, f64), to: (f64, f64)) {
    let area = Rect::new(Point::from_mm(from.0, from.1), Point::from_mm(to.0, to.1));
    world.spawn_entity((Zone::keepout(area, 0b11),));
}

#[test]
fn a_pad_on_no_net_is_gone_round() {
    let (mut world, library) = pads(
        &[
            (Some("A"), 5.0, 10.0),
            (None, 15.0, 10.0),
            (Some("A"), 25.0, 10.0),
        ],
        2,
    );
    let (result, counts) = routed(&mut world, &library);
    assert_eq!((result.status, counts), (RoutingStatus::Complete, [0; 6]));
    assert!(
        result.routes.len() > 1,
        "the straight way runs over the pad"
    );
}

/// Two nets that cross: the second is searched for across the first.
#[test]
fn what_is_in_the_way_is_taken_up_and_laid_elsewhere() {
    let at = [
        (Some("A"), 15.0, 10.0),
        (Some("A"), 25.0, 10.0),
        (Some("B"), 20.0, 8.5),
        (Some("B"), 20.0, 11.5),
    ];
    let (mut world, library) = pads(&at, 2);
    // No via, and no way round B's pads but the long one.
    for x in [14.0, 16.0, 24.0, 26.0] {
        keepout(&mut world, (x - 0.1, 1.0), (x + 0.1, 9.0));
    }
    let (result, counts) = routed(&mut world, &library);
    assert_eq!((result.status, counts), (RoutingStatus::Complete, [0; 6]));
}

#[test]
fn a_pin_with_no_way_in_stays_open_and_the_rest_are_joined() {
    let at = [5.0, 12.0, 19.0, 30.0].map(|x| (Some("A"), x, 10.0));
    let (mut world, library) = pads(&at, 2);
    keepout(&mut world, (8.0, 6.0), (16.0, 8.0));
    keepout(&mut world, (8.0, 12.0), (16.0, 14.0));
    keepout(&mut world, (8.0, 6.0), (10.0, 14.0));
    keepout(&mut world, (14.0, 6.0), (16.0, 14.0));
    let (result, counts) = routed(&mut world, &library);
    assert_eq!(result.status, RoutingStatus::Partial { unrouted_count: 1 });
    assert_eq!(counts, [0, 0, 0, 0, 1, 0]);
}

/// No track may end anywhere on the middle pad, so there is nothing to aim at.
#[test]
fn a_pad_under_a_keepout_stays_open_and_the_rest_are_joined() {
    let at = [5.0, 12.0, 30.0].map(|x| (Some("A"), x, 10.0));
    let (mut world, library) = pads(&at, 2);
    keepout(&mut world, (11.0, 9.0), (13.0, 11.0));
    let (result, counts) = routed(&mut world, &library);
    assert_eq!(result.status, RoutingStatus::Partial { unrouted_count: 1 });
    assert_eq!(counts, [0, 0, 0, 0, 1, 0]);

    // And with that pad the only other one of its net, aimed from and aimed at.
    for at in [[at[0], at[1]], [at[1], at[0]]] {
        let (mut world, library) = pads(&at, 2);
        keepout(&mut world, (11.0, 9.0), (13.0, 11.0));
        let (result, _) = routed(&mut world, &library);
        assert_eq!(result.status, RoutingStatus::Partial { unrouted_count: 1 });
        assert!(result.routes.is_empty());
    }
}

/// A net that asks for 2 mm gets 2 mm, from the net laid after it and from the
/// one laid before.
#[test]
fn a_net_keeps_the_clearance_the_design_gives_it() {
    let at = [
        (Some("A"), 5.0, 9.0),
        (Some("A"), 15.0, 9.0),
        (Some("HV"), 5.0, 12.0),
        (Some("HV"), 25.0, 12.0),
        (Some("B"), 5.0, 15.0),
        (Some("B"), 35.0, 15.0),
        (None, 15.0, 12.0),
    ];
    let (mut world, library) = pads(&at, 2);
    let high = world.intern_net("HV");
    let clearance = Nm::from_mm(2.0);
    world.set_net_constraints(
        high,
        NetConstraints {
            clearance: Some(clearance),
            ..NetConstraints::default()
        },
    );
    let (result, counts) = routed(&mut world, &library);
    assert_eq!((result.status, counts), (RoutingStatus::Complete, [0; 6]));
    let (of_high, others): (Vec<_>, Vec<_>) = result.routes.iter().partition(|s| s.net_id == high);
    let ends = |p: Point| [p.x.0, p.y.0];
    for s in &of_high {
        for o in others.iter().filter(|o| o.layer == s.layer) {
            let apart = cypcb_drc::rules::clearance::segment_distance(
                ends(s.start),
                ends(s.end),
                ends(o.start),
                ends(o.end),
            );
            let gap = apart - s.width.0 / 2 - o.width.0 / 2;
            assert!(gap >= clearance.0, "{gap} nm between {s:?} and {o:?}");
        }
        // The pad on no net beside its straight way.
        let pad = ends(Point::from_mm(15.0, 12.0));
        let apart =
            cypcb_drc::rules::clearance::segment_distance(ends(s.start), ends(s.end), pad, pad);
        assert!(s.layer != Layer::TopCopper || apart >= clearance.0 + s.width.0 / 2 + 300_000);
    }
}

/// A relay has its coil and its mains contacts in one part. Each pad is
/// measured with the clearance of its own net, here and by the checker, which
/// finds no clearance row on the routed board. While it asked the largest
/// clearance of any of the part's nets round all of its pads, it found rows
/// round the relays where every track kept its class.
#[test]
fn the_mains_board_keeps_each_class_from_the_pads_of_the_others() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/mains-sequencer.cypcb");
    let source = std::fs::read_to_string(file).expect("the example reads");
    let parsed = cypcb_parser::parse(&source);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let mut world = BoardWorld::new();
    let mut library = FootprintLibrary::new();
    let synced = cypcb_world::sync_ast_to_world(&parsed.value, &source, &mut world, &mut library);
    assert!(synced.errors.is_empty(), "{:?}", synced.errors);
    let (result, counts) = routed(&mut world, &library);
    assert_eq!(result.status, RoutingStatus::Complete);
    assert_eq!(
        counts[0], 0,
        "the checker finds a clearance row the router laid"
    );

    let rules = ruleset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
    let needed = |net: NetId| rules.constraints_for_net(net.id()).min_clearance.0;
    let (mut asked, mut of_mains) = (0, 0);
    for pad in cypcb_drc::rules::net_pads(&mut world, &library) {
        for s in result.routes.iter().filter(|s| s.net_id != pad.net) {
            if pad.mask & s.layer.to_copper_mask() == 0 {
                continue;
            }
            let needed = needed(pad.net).max(needed(s.net_id));
            let gap = pad.distance_to(s.start, s.end) - s.width.0 / 2;
            assert!(gap >= needed, "{gap} of {needed} nm: {s:?} and {pad:?}");
            asked += 1;
            of_mains += usize::from(needed == Nm::from_mm(3.0).0);
        }
    }
    assert!(asked > 10_000 && of_mains > 1_000, "{asked}, {of_mains}");
}

/// The class of the first net of a design is its own and not the board's.
#[test]
fn the_class_of_the_first_net_is_not_given_to_the_others() {
    let at = [
        (Some("FIRST"), 5.0, 4.0),
        (Some("FIRST"), 35.0, 4.0),
        (Some("B"), 5.0, 12.0),
        (Some("B"), 35.0, 12.0),
    ];
    let (mut world, library) = pads(&at, 2);
    let first = world.intern_net("FIRST");
    assert_eq!(first.id(), 0);
    let wide = Nm::from_mm(0.5);
    world.set_net_constraints(
        first,
        NetConstraints {
            width: Some(wide),
            ..NetConstraints::default()
        },
    );
    let (result, counts) = routed(&mut world, &library);
    assert_eq!((result.status, counts), (RoutingStatus::Complete, [0; 6]));
    let least = RulesPreset::JlcpcbStandard2Layer
        .constraints()
        .min_trace_width;
    for s in &result.routes {
        assert_eq!(s.width, if s.net_id == first { wide } else { least });
    }
}

/// Shut the top layer left of x = 14 everywhere but in a box.
fn pocket(world: &mut BoardWorld, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) {
    for (from, to) in [
        ((0.0, 0.0), (14.0, y0)),
        ((0.0, y1), (14.0, 20.0)),
        ((0.0, y0), (x0, y1)),
        ((x1, y0), (14.0, y1)),
    ] {
        shut_on_top(world, from, to);
    }
}

fn shut_on_top(world: &mut BoardWorld, from: (f64, f64), to: (f64, f64)) {
    let area = Rect::new(Point::from_mm(from.0, from.1), Point::from_mm(to.0, to.1));
    world.spawn_entity((Zone::keepout(area, 0b01),));
}

/// The pocket round the first pad has room for a via right of it, between x 10.2
/// and 11.0, and left of it. The right is the short way, and all of it is within
/// 0.5 mm of the hole when the hole is drilled at y 9.
#[test]
fn a_via_keeps_off_a_hole_that_is_there() {
    for (hole_at, right) in [(9.0, false), (8.0, true)] {
        let at = [(Some("A"), 9.6, 10.0), (Some("A"), 30.0, 10.0)];
        let (mut world, mut library) = pads(&at, 2);
        let hole = Footprint {
            placement_origin: None,
            name: "HOLE".into(),
            description: String::new(),
            bounds: Rect::new(Point::ORIGIN, Point::ORIGIN),
            courtyard: Rect::new(Point::ORIGIN, Point::ORIGIN),
            silk: Vec::new(),
            pads: vec![PadDef {
                hole_offset: None,
                number: "1".into(),
                shape: PadShape::Circle,
                position: Point::ORIGIN,
                size: (Nm::from_mm(1.0), Nm::from_mm(1.0)),
                drill: Some(Nm::from_mm(1.0)),
                slot: None,
                layers: vec![Layer::TopCopper, Layer::BottomCopper],
                mask_margin: None,
                paste: Default::default(),
                clearance: None,
                drawn: Vec::new(),
                rotation: Rotation::ZERO,
            }],
        }
        .with_courtyard_holding_its_pads();
        library.register(hole);
        world.spawn_component(
            RefDes::new("H1"),
            Value::new(""),
            Position(Point::from_mm(10.6, hole_at)),
            Rotation::ZERO,
            FootprintRef::new("HOLE"),
            NetConnections::new(),
        );
        pocket(&mut world, (7.5, 9.65), (11.35, 10.35));
        let (result, counts) = routed(&mut world, &library);
        assert_eq!(counts[..4], [0; 4], "{JUDGED:?}");
        assert_eq!(result.status, RoutingStatus::Complete);
        let first = result.vias.iter().map(|v| v.position.x).min();
        assert_eq!(first > Some(Nm::from_mm(9.6)), right);
    }
}

/// A wall on the top between two pads is passed below, through two holes. The
/// nearest two places are 0.7 mm apart, which leaves 0.4 mm between the holes
/// where the build asks 0.5, so the second is drilled behind its pad.
#[test]
fn two_vias_of_one_way_keep_their_distance() {
    for (left, right, between) in [(10.6, 12.5, false), (10.3, 12.8, true)] {
        let at = [(Some("A"), left, 10.0), (Some("A"), right, 10.0)];
        let (mut world, library) = pads(&at, 2);
        pocket(&mut world, (9.9, 9.65), (14.0, 10.35));
        shut_on_top(&mut world, (11.54, 9.6), (11.56, 10.4));
        let (result, counts) = routed(&mut world, &library);
        assert_eq!((result.status, counts), (RoutingStatus::Complete, [0; 6]));
        assert_eq!(result.vias.len(), 2);
        let furthest = result.vias.iter().map(|v| v.position.x).max();
        assert_eq!(furthest < Some(Nm::from_mm(right)), between);
    }
}

/// The short way round the pad in the middle runs 0.3 mm from the edge with no
/// room for the 0.3 mm the build asks; the long way is the one to take.
#[test]
fn a_track_keeps_off_the_edge() {
    let at = [
        (Some("A"), 5.0, 0.6),
        (None, 20.0, 0.8),
        (Some("A"), 35.0, 0.6),
    ];
    let (mut world, library) = pads(&at, 2);
    let (result, counts) = routed(&mut world, &library);
    assert_eq!((result.status, counts), (RoutingStatus::Complete, [0; 6]));
}

/// On four layers of a build with no blind vias a change from the top to an
/// inner layer is a hole through the board.
#[test]
fn a_layer_change_is_drilled_through_and_wide_enough() {
    let at = [(Some("A"), 5.0, 10.0), (Some("A"), 35.0, 10.0)];
    let (mut world, library) = pads(&at, 4);
    let wall = Rect::new(Point::from_mm(19.0, 0.0), Point::from_mm(21.0, 20.0));
    // On every layer but the first inner one.
    world.spawn_entity((Zone::keepout(wall, 0b1011),));
    let (result, counts) = routed(&mut world, &library);
    assert_eq!((result.status, counts), (RoutingStatus::Complete, [0; 6]));
    assert_eq!(result.vias.len(), 2);
    for via in &result.vias {
        let ends = [via.start_layer, via.end_layer];
        assert!(ends.contains(&Layer::TopCopper) && ends.contains(&Layer::BottomCopper));
        assert!(via.outer_diameter >= Nm::from_mm(0.45), "{via:?}");
    }
}

/// Search the board with two variants, the one that keeps clear listed last,
/// and say what came back and how many rows the checker finds after it.
fn searched(
    world: &mut BoardWorld,
    library: &FootprintLibrary,
    until_clean: bool,
) -> (Vec<VariantResult>, usize) {
    world.set_footprints(library.clone());
    world.rebuild_spatial_index_from_library(library);
    let preset = preset_for_world(RulesPreset::JlcpcbStandard2Layer, world);
    let rules = ruleset_for_world(preset, world);
    let judge = DesignRules::from_constraints(&preset.constraints());
    let mut configs = default_variant_configs();
    configs.retain(|c| [KEEPS_CLEAR, "PathFinder Default"].contains(&c.name.as_str()));
    assert_eq!(configs.len(), 2);
    assert_eq!(configs[1].name, KEEPS_CLEAR);
    let search = if until_clean {
        generate_until_clean
    } else {
        generate_variants
    };
    let results = search(world, library, &rules, &judge, &configs);
    world.rebuild_spatial_index_from_library(library);
    let rows = run_drc(world, &judge).violations.len();
    (results, rows)
}

#[test]
fn the_search_stops_at_a_board_with_nothing_left_to_win() {
    let clean = [(Some("A"), 5.0, 10.0), (Some("A"), 35.0, 10.0)];
    // A pad 0.05 mm from the edge is there whatever the router does.
    let by_the_edge = [(Some("A"), 5.0, 0.35), (Some("A"), 35.0, 10.0)];
    for (at, rows_of_the_board) in [(clean, 0), (by_the_edge, 1)] {
        let (mut world, library) = pads(&at, 2);
        let (results, rows) = searched(&mut world, &library, true);
        assert_eq!(results.len(), 1, "{rows_of_the_board}");
        assert_eq!(results[0].name, KEEPS_CLEAR);
        // The copper is on the board, and the pins are joined by it.
        assert!(!results[0].routes.is_empty());
        assert_eq!(rows, rows_of_the_board);
        assert_eq!(results[0].score.drc_violations as usize, rows);

        let (mut world, library) = pads(&at, 2);
        let (every, _) = searched(&mut world, &library, false);
        assert_eq!(every.len(), 2, "the whole search stops nowhere");
    }
}

#[test]
fn the_search_goes_on_where_a_pin_is_open() {
    let at = [5.0, 12.0, 30.0].map(|x| (Some("A"), x, 10.0));
    let (mut world, library) = pads(&at, 2);
    keepout(&mut world, (11.0, 9.0), (13.0, 11.0));
    let (results, _) = searched(&mut world, &library, true);
    assert_eq!(results.len(), 2);
}

/// The one way on the top runs across a plane of it, whose far half then
/// reaches no pad: a finding no board without the track has.
#[test]
fn the_search_goes_on_where_the_router_left_a_finding() {
    let at = [
        (Some("A"), 5.0, 10.0),
        (Some("A"), 35.0, 10.0),
        (Some("G"), 20.0, 5.0),
    ];
    let (mut world, library) = pads(&at, 2);
    let ground = world.intern_net("G");
    let plane = Rect::new(Point::from_mm(8.0, 1.0), Point::from_mm(32.0, 19.0));
    let top = Layer::TopCopper.to_copper_mask();
    world.spawn_entity((Zone::copper_pour_for_net(plane, top, ground),));
    let (results, rows) = searched(&mut world, &library, true);
    assert_eq!(results.len(), 2);
    let kept = results.iter().find(|r| r.name == KEEPS_CLEAR);
    let kept = kept.expect("the router that keeps clear routes it");
    assert_eq!((kept.incomplete(), kept.score.drc_violations), (0, 1));
    assert!(rows <= 1, "the best of the two is on the board: {rows}");
}
