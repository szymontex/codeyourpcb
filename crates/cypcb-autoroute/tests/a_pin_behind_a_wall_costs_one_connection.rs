//! A pin the router cannot reach costs its net one connection, not the rest.
//!
//! `cargo test -p cypcb-autoroute --test a_pin_behind_a_wall_costs_one_connection`
//!
//! Four pins of one net in a row, the second in a box no copper may enter.
//! Until 2026-12-19 the net ended at that pin, and the two beyond it were left
//! open with nothing in their way: nine pins on the one net of `issue22010`.

use cypcb_autoroute::variant::{default_variant_configs, generate_variants};
use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_core::{Nm, Point, Rect};
use cypcb_drc::presets::DesignRules;
use cypcb_drc::{run_drc, ViolationKind};
use cypcb_router::{apply_routes, RoutingStatus};
use cypcb_rules::presets::{PresetRuleSet, RulesPreset};
use cypcb_world::components::trace::{Trace, TraceSegment, TraceSource};
use cypcb_world::components::zone::{KeepoutKind, KeepoutKinds, Zone};
use cypcb_world::components::{FootprintRef, Layer, NetConnections, PadShape, PinConnection};
use cypcb_world::footprint::{Footprint, FootprintLibrary, PadDef};
use cypcb_world::{BoardWorld, Position, RefDes, Rotation, Value};

/// The middle of the box, and the pin in it.
const WALLED: (f64, f64) = (12.0, 10.0);

fn board() -> (BoardWorld, FootprintLibrary) {
    let mut world = BoardWorld::new();
    world.set_board("t".to_string(), (Nm::from_mm(40.0), Nm::from_mm(20.0)), 2);
    let mut library = FootprintLibrary::new();
    library.register(
        Footprint {
            placement_origin: None,
            name: "PAD1".into(),
            description: String::new(),
            bounds: Rect::new(Point::ORIGIN, Point::ORIGIN),
            courtyard: Rect::new(Point::ORIGIN, Point::ORIGIN),
            silk: Vec::new(),
            pads: vec![PadDef {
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
            }],
        }
        .with_courtyard_holding_its_pads(),
    );
    world.set_footprints(library.clone());
    for (i, at) in [(5.0, 10.0), WALLED, (19.0, 10.0), (30.0, 10.0)]
        .into_iter()
        .enumerate()
    {
        let net = world.intern_net("SIG");
        let mut connections = NetConnections::new();
        connections.add(PinConnection::new("1".to_string(), net));
        world.spawn_component(
            RefDes::new(format!("J{}", i + 1)),
            Value::new(""),
            Position(Point::from_mm(at.0, at.1)),
            Rotation::ZERO,
            FootprintRef::new("PAD1"),
            connections,
        );
    }
    // Four bars on both layers, 2mm wide, round a 4mm square.
    let (x, y) = WALLED;
    for (from, to) in [
        ((x - 4.0, y - 4.0), (x + 4.0, y - 2.0)),
        ((x - 4.0, y + 2.0), (x + 4.0, y + 4.0)),
        ((x - 4.0, y - 4.0), (x - 2.0, y + 4.0)),
        ((x + 2.0, y - 4.0), (x + 4.0, y + 4.0)),
    ] {
        let bar = Rect::new(Point::from_mm(from.0, from.1), Point::from_mm(to.0, to.1));
        world.spawn_entity((Zone::keepout(bar, 0b11),));
    }
    world.rebuild_spatial_index_from_library(&library);
    (world, library)
}

/// What the checks say of the copper the world holds.
fn kinds(world: &mut BoardWorld, rules: &DesignRules) -> Vec<(ViolationKind, i64)> {
    run_drc(world, rules)
        .violations
        .iter()
        .filter(|v| {
            matches!(
                v.kind,
                ViolationKind::UnroutedPin | ViolationKind::NetSplit | ViolationKind::Clearance
            )
        })
        .map(|v| (v.kind, v.location.x.raw() / 1_000_000))
        .collect()
}

#[test]
fn the_pins_beyond_the_walled_one_are_joined() {
    let (mut world, library) = board();
    let preset = RulesPreset::from_name("jlcpcb").expect("the preset");
    let rules = PresetRuleSet::new(preset);
    let result = route_board(&mut world, &library, &rules, &AutorouteConfig::default());
    assert_eq!(result.status, RoutingStatus::Partial { unrouted_count: 1 });
    assert!(result.finishing.is_none(), "what is found is laid");

    apply_routes(&mut world, &result);
    world.rebuild_spatial_index_from_library(&library);
    let rules = DesignRules::from_constraints(&preset.constraints());
    assert_eq!(
        kinds(&mut world, &rules),
        [(ViolationKind::UnroutedPin, WALLED.0 as i64)]
    );
}

#[test]
fn the_winner_of_the_variants_gets_them_too_and_is_scored_with_them() {
    let (mut world, library) = board();
    let preset = RulesPreset::from_name("jlcpcb").expect("the preset");
    let rules = PresetRuleSet::new(preset);
    let design_rules = DesignRules::from_constraints(&preset.constraints());
    let configs = default_variant_configs();
    let results = generate_variants(&mut world, &library, &rules, &design_rules, &configs[..3]);

    assert_eq!(results[0].unrouted, 1, "{}", results[0].name);
    assert_eq!(results[0].score.unrouted_pins, 1);
    assert_eq!(
        kinds(&mut world, &design_rules),
        [(ViolationKind::UnroutedPin, WALLED.0 as i64)],
        "the world holds the winner"
    );
    // The ones it was chosen over stay as they were compared.
    assert!(results[1..].iter().all(|other| other.unrouted > 1));
}

/// The net is 2mm wide, and 1.1mm from the middle of the way to the last pin
/// another net has a trace. The search walks cells and knows nothing of the
/// width, so it finds that way; on the board it would be copper on copper.
fn wide_beside(neighbour: impl FnOnce(&mut BoardWorld, &FootprintLibrary)) -> usize {
    let (mut world, library) = board();
    let net = world.intern_net("SIG");
    let mut asks = world.net_constraints(net).unwrap_or_default();
    asks.width = Some(Nm::from_mm(2.0));
    world.set_net_constraints(net, asks);
    neighbour(&mut world, &library);
    world.rebuild_spatial_index_from_library(&library);
    let preset = RulesPreset::from_name("jlcpcb").expect("the preset");
    let rules = PresetRuleSet::new(preset);
    let result = route_board(&mut world, &library, &rules, &AutorouteConfig::default());
    match result.status {
        RoutingStatus::Partial { unrouted_count } => unrouted_count,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_wide_net_is_not_laid_on_copper_the_file_drew() {
    assert_eq!(wide_beside(|_, _| {}), 1, "the control: the way is clear");
    let left = wide_beside(|world, _| {
        for (y, layer) in [8.9, 11.1]
            .into_iter()
            .flat_map(|y| [(y, Layer::TopCopper), (y, Layer::BottomCopper)])
        {
            let mut trace = Trace::new(world.intern_net("OTHER"));
            trace.layer = layer;
            trace.width = Nm::from_mm(0.25);
            trace.source = TraceSource::Manual;
            trace.segments = vec![TraceSegment::new(
                Point::from_mm(21.0, y),
                Point::from_mm(28.0, y),
            )];
            world.spawn_entity((trace,));
        }
    });
    assert_eq!(left, 2, "the last pin stays open");
}

/// The way out of a pin is along the net's own copper, and until it was told to
/// start where it leaves that copper, the added path drew it again: on this
/// board three holes more within 0.5mm of another, two of them drilled twice in
/// one place, and nine corners more where copper lies on copper.
#[test]
fn what_is_added_is_not_drawn_on_top_of_what_is_there() {
    // As the negotiation leaves the board, with one pin less open: 12 of them.
    assert_eq!(
        counted(
            "stm32_breakout.kicad_pcb",
            [
                ViolationKind::HoleToHole,
                ViolationKind::AcidTrap,
                ViolationKind::UnroutedPin,
            ],
        ),
        [14, 25, 11]
    );
    // With the vias of a net not read as laid, a way down one is drilled again,
    // refused for it, and five nets stay in pieces.
    assert_eq!(
        counted(
            "multi_ic.kicad_pcb",
            [ViolationKind::HoleToHole, ViolationKind::NetSplit],
        ),
        // 11 and 2 until 2026-12-19, with blind vias its house does not drill.
        [4, 5]
    );
}

/// How many violations of each kind a benchmark board has once it is routed.
fn counted<const N: usize>(board: &str, kinds: [ViolationKind; N]) -> [usize; N] {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/benchmark")
        .join(board);
    let parsed = cypcb_kicad::parse_kicad_pcb(&file).expect("the fixture is read");
    let (mut world, library) = (parsed.world, parsed.library);
    let preset = cypcb_drc::preset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
    let rules = cypcb_drc::ruleset_for_world(preset, &world);
    let result = route_board(&mut world, &library, &rules, &AutorouteConfig::default());
    apply_routes(&mut world, &result);
    world.rebuild_spatial_index_from_library(&library);
    let report = run_drc(
        &mut world,
        &DesignRules::from_constraints(&preset.constraints()),
    );
    kinds.map(|kind| report.violations.iter().filter(|v| v.kind == kind).count())
}

/// The last pin is on the bottom and the rest on the top, and a via may stand
/// only in a window 2.4mm square. Returns how many connections stay open.
fn one_window_for_a_via(hole_in_it: bool) -> usize {
    let (mut world, mut library) = board();
    let pad = |name: &str, drill: Option<f64>, layers: Vec<Layer>| {
        let mut footprint = library.get("PAD1").expect("the pin").clone();
        footprint.name = name.into();
        footprint.pads[0].layers = layers;
        if let Some(drill) = drill {
            footprint.pads[0].shape = PadShape::Circle;
            footprint.pads[0].size = (Nm::from_mm(drill), Nm::from_mm(drill));
            footprint.pads[0].drill = Some(Nm::from_mm(drill));
        }
        footprint
    };
    let below = pad("BELOW", None, vec![Layer::BottomCopper]);
    let hole = pad("HOLE", Some(0.5), Vec::new());
    library.register(below);
    library.register(hole);
    world.set_footprints(library.clone());
    let net = world.intern_net("SIG");
    let mut spawn = |name: &str, at: (f64, f64), on: &str, pins: NetConnections| {
        world.spawn_component(
            RefDes::new(name.to_string()),
            Value::new(""),
            Position(Point::from_mm(at.0, at.1)),
            Rotation::ZERO,
            FootprintRef::new(on),
            pins,
        );
    };
    let mut pin = NetConnections::new();
    pin.add(PinConnection::new("1".to_string(), net));
    spawn("J5", (34.0, 10.0), "BELOW", pin);
    if hole_in_it {
        spawn("H1", (25.0, 10.0), "HOLE", NetConnections::new());
    }
    let (left, right, down, up) = (23.8, 26.2, 8.8, 11.2);
    for (from, to) in [
        ((0.0, 0.0), (left, 20.0)),
        ((right, 0.0), (40.0, 20.0)),
        ((left, 0.0), (right, down)),
        ((left, up), (right, 20.0)),
    ] {
        let area = Rect::new(Point::from_mm(from.0, from.1), Point::from_mm(to.0, to.1));
        world.spawn_entity((
            Zone::keepout(area, 0b11),
            KeepoutKinds::of_kinds(&[KeepoutKind::Vias]),
        ));
    }
    world.rebuild_spatial_index_from_library(&library);
    let preset = RulesPreset::from_name("jlcpcb").expect("the preset");
    let rules = PresetRuleSet::new(preset);
    let result = route_board(&mut world, &library, &rules, &AutorouteConfig::default());
    match result.status {
        RoutingStatus::Partial { unrouted_count } => unrouted_count,
        other => panic!("{other:?}"),
    }
}

/// The search finds a place in the window that clears the hole in its middle as
/// copper; drilled there, the via is less than 0.5mm from it.
#[test]
fn a_new_hole_is_not_drilled_beside_a_hole_of_the_board() {
    assert_eq!(one_window_for_a_via(false), 1, "the control: a via fits");
    assert_eq!(one_window_for_a_via(true), 2, "the pin below stays open");
}
