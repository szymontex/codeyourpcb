//! Copper is the same copper whether the model holds it as one trace whose
//! segments differ in width or as one trace for each width.
//!
//! `cargo test -p cypcb-cli --test one_trace_of_two_widths_is_two_traces`
//!
//! A KiCad board is read into one trace per net and layer, so a net that runs
//! at 1mm and at 0.2mm there is one trace; the same net written as two `trace`
//! blocks is two. Everything that reads copper is asked about both boards and
//! has to answer the same. A reader that takes the trace's width for every
//! segment answers for a board that is 1mm wide throughout.

use cypcb_autoroute::clearance_field::ClearanceField;
use cypcb_autoroute::grid::RoutingGrid;
use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_drc::presets::PresetRules;
use cypcb_drc::ruleset_for_world;
use cypcb_export::gerber::copper::export_copper_layer;
use cypcb_export::{coords::CoordinateFormat, stamp::Stamp};
use cypcb_rules::presets::RulesPreset;
use cypcb_world::components::trace::Trace;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{in_build_order, sync_ast_to_world, BoardWorld, Entity, Layer};

/// `SIG` and `CLK` each run wide, then thin. What lies beside the thin half is
/// clear of it and would not be clear of one as wide as the first: a pad of
/// the same net 0.2mm off its edge, the end of the wide half of `SIG`, a
/// foreign trace, two pins to be joined.
const SOURCE: &str = r#"version 1

board widths {
    size 44mm x 30mm
    layers 2
    fab jlcpcb
    teardrops
    stackup {
        copper 1oz
        core 1.5mm dk 4.5
        copper 1oz
    }
}

footprint ONE {
    pad 1 rect at 0mm, 0mm size 1mm x 1mm
}

footprint SMALL {
    pad 1 rect at 0mm, 0mm size 0.3mm x 0.3mm
}

component A1 generic "ONE" { at 4mm, 6mm }
component A2 generic "ONE" { at 30mm, 6mm }
component A3 generic "ONE" { at 24mm, 6.8mm }
component C1 generic "ONE" { at 4mm, 14mm }
component C2 generic "ONE" { at 30mm, 14mm }
component R1 generic "SMALL" { at 18mm, 14.6mm }
component R2 generic "SMALL" { at 26mm, 14.6mm }

net SIG [current 1A] { A1.1 A2.1 A3.1 }
net CLK [impedance 50ohm] { C1.1 C2.1 }
net BUS { R1.1 R2.1 }
net NEAR
net GND

trace SIG {
    layer Top
    width 1mm
    locked
    path 4mm,6mm -> 15mm,6mm
}
trace SIG {
    layer Top
    width 0.2mm
    locked
    path 15.7mm,6mm -> 30mm,6mm
}
trace CLK {
    layer Top
    width 1mm
    locked
    path 4mm,14mm -> 15mm,14mm
}
trace CLK {
    layer Top
    width 0.2mm
    locked
    path 15mm,14mm -> 30mm,14mm
}

trace NEAR {
    layer Top
    width 0.2mm
    locked
    path 17mm,5.5mm -> 22mm,5.5mm
}

zone ground {
    bounds 1mm, 1mm to 43mm, 9mm
    layer Top
    net GND
}
"#;

fn two_traces_each() -> (BoardWorld, FootprintLibrary) {
    let parsed = cypcb_parser::parse(SOURCE);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let mut world = BoardWorld::new();
    let mut library = FootprintLibrary::new();
    let result = sync_ast_to_world(&parsed.value, SOURCE, &mut world, &mut library);
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    world.set_footprints(library.clone());
    world.rebuild_spatial_index_from_library(&library);
    (world, library)
}

/// The same board, with each net's copper in one trace.
fn one_trace_each() -> (BoardWorld, FootprintLibrary) {
    let (mut world, library) = two_traces_each();
    let ecs = world.ecs_mut();
    let traces: Vec<(Entity, Trace)> = in_build_order::<(Entity, &Trace)>(ecs)
        .into_iter()
        .map(|(entity, trace)| (entity, trace.clone()))
        .collect();
    let mut kept: Vec<(Entity, Trace)> = Vec::new();
    for (entity, trace) in traces {
        let Some((_, first)) = kept.iter_mut().find(|(_, k)| k.net_id == trace.net_id) else {
            kept.push((entity, trace));
            continue;
        };
        for mut segment in trace.segments {
            segment.width = Some(trace.width);
            first.segments.push(segment);
        }
        ecs.despawn(entity);
    }
    assert_eq!(kept.len(), 3, "SIG, NEAR and CLK");
    for (entity, trace) in kept {
        ecs.entity_mut(entity).insert(trace);
    }
    world.rebuild_spatial_index_from_library(&library);
    (world, library)
}

/// What the checker finds, without the entities, which differ.
fn found(world: &mut BoardWorld) -> Vec<String> {
    let result = cypcb_drc::run_drc(world, &RulesPreset::JlcpcbStandard2Layer.rules());
    let mut rows: Vec<String> = result
        .violations
        .iter()
        .map(|v| {
            format!(
                "{:?} {} at {:?} {:?}",
                v.kind, v.message, v.location, v.actual
            )
        })
        .collect();
    rows.sort();
    rows
}

#[test]
fn the_checker_finds_the_same() {
    let (mut two, _) = two_traces_each();
    let (mut one, _) = one_trace_each();
    let expected = found(&mut two);
    for kind in ["TraceCurrent", "Impedance", "UnroutedPin", "NetSplit"] {
        let says = expected.iter().any(|row| row.starts_with(kind));
        assert!(says, "the board asks about {kind}: {expected:#?}");
    }
    assert!(!expected.iter().any(|row| row.starts_with("Clearance")));
    assert_eq!(found(&mut one), expected);
}

#[test]
fn the_fabricator_gets_the_same_copper() {
    let gerber = |(mut world, library): (BoardWorld, FootprintLibrary)| {
        export_copper_layer(
            &mut world,
            &library,
            Layer::TopCopper,
            &CoordinateFormat::FORMAT_MM_2_6,
            Stamp::UNIX_EPOCH,
        )
        .expect("the layer is written")
    };
    let (one, two) = (gerber(one_trace_each()), gerber(two_traces_each()));
    assert!(two.contains("G36*"), "the pour and the fillets are drawn");
    assert_eq!(one, two);
}

#[test]
fn another_router_is_handed_the_same_wires() {
    let dsn = |(mut world, library): (BoardWorld, FootprintLibrary)| {
        let mut out = Vec::new();
        cypcb_router::export_dsn(&mut world, &library, &mut out).expect("the file is written");
        String::from_utf8(out).expect("text")
    };
    let (one, two) = (dsn(one_trace_each()), dsn(two_traces_each()));
    assert_eq!(two.matches("(wire").count(), 5, "{two}");
    assert_eq!(one, two);
}

#[test]
fn the_router_finds_the_same_way_past_it() {
    let route = |(mut world, library): (BoardWorld, FootprintLibrary)| {
        let rules = ruleset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
        let found = route_board(&mut world, &library, &rules, &AutorouteConfig::default());
        let bus = world.get_net("BUS");
        found
            .routes
            .into_iter()
            .filter(|segment| Some(segment.net_id) == bus)
            .map(|segment| (segment.layer, segment.start, segment.end))
            .collect::<Vec<_>>()
    };
    let (one, two) = (route(one_trace_each()), route(two_traces_each()));
    assert!(!two.is_empty());
    assert_eq!(one, two);
}

/// Every cell the router may not use, and every cell it measures its distance
/// to copper from.
#[test]
fn the_router_is_shown_the_same_copper() {
    let maps = |(mut world, library): (BoardWorld, FootprintLibrary)| {
        let rules = ruleset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
        let grid = RoutingGrid::from_board(&mut world, &library, &rules, 100_000).expect("a grid");
        let field = ClearanceField::from_board(&mut world, &library, &grid);
        let mut blocked = Vec::new();
        let mut copper = Vec::new();
        for y in 0..grid.height() {
            for x in 0..grid.width() {
                blocked.push(grid.cell(x, y, 0));
                copper.push(field.is_copper(x, y, 0));
            }
        }
        (blocked, copper)
    };
    let (one, two) = (maps(one_trace_each()), maps(two_traces_each()));
    assert!(two.0.iter().any(|cell| *cell != 0) && two.1.contains(&true));
    assert!(one.0 == two.0, "the cells a track may not use differ");
    assert!(one.1 == two.1, "the cells that hold copper differ");
}
