//! A layer change is drilled as a hole the build makes.
//!
//! `cargo test -p cypcb-autoroute --test the_router_drills_what_the_build_drills`
//!
//! The router drew a via between the two layers of the step and read neither
//! the house's word on blind vias nor the design's list of drill pairs, so
//! `check` refused 128 vias the router had drawn itself, on 6 of 102 boards
//! (measured 2026-12-19). Now each step takes the shortest span `via-span`
//! allows, and the search, the spacing and the copper all read that span.

use cypcb_autoroute::grid::{index_to_layer, layer_to_index, RoutingGrid};
use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_drc::{ruleset_for_world, run_drc, DesignRules, ViolationKind};
use cypcb_rules::presets::RulesPreset;
use cypcb_rules::RoutingRuleSet;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::Layer::{self, BottomCopper, Inner, TopCopper};
use cypcb_world::{sync_ast_to_world, BoardWorld};

const IN1: Layer = Inner(0);
const IN2: Layer = Inner(1);

/// Two pads on the top of a four-layer board, and a strip no copper may enter
/// on either face between them: the net has to go inside.
fn board(drills: &str) -> (BoardWorld, FootprintLibrary) {
    let source = format!(
        r#"version 1

board spans {{
    size 30mm x 12mm
    layers 4

    stackup {{
        copper "F.Cu" 1oz
        prepreg "dielectric 1" 0.2mm material "7628" dk 4.5
        copper "In1.Cu" 0.5oz
        core "dielectric 2" 1.0mm material "FR4" dk 4.6
        copper "In2.Cu" 0.5oz
        prepreg "dielectric 3" 0.2mm material "7628" dk 4.5
        copper "B.Cu" 1oz
{drills}    }}
}}

footprint PAD1 {{
    description "one pad on the face it is placed on"
    courtyard 2mm x 2mm

    pad 1 rect at 0mm, 0mm size 1mm x 1mm
}}

component J1 connector "PAD1" {{
    value "in"
    at 5mm, 6mm
}}

component J2 connector "PAD1" {{
    value "out"
    at 25mm, 6mm
}}

net SIG {{
    J1.1
    J2.1
}}

keepout top {{
    bounds 13mm, 0mm to 17mm, 12mm
    layer Top
}}

keepout bottom {{
    bounds 13mm, 0mm to 17mm, 12mm
    layer Bottom
}}
"#
    );
    let parsed = cypcb_parser::parse(&source);
    assert!(parsed.is_ok(), "the board parses: {:?}", parsed.errors);
    let mut world = BoardWorld::new();
    let mut library = FootprintLibrary::new();
    let synced = sync_ast_to_world(&parsed.value, &source, &mut world, &mut library);
    assert!(synced.errors.is_empty(), "it loads: {:?}", synced.errors);
    (world, library)
}

/// What the router drills for a step between these layers at this house.
fn drilled(
    house: RulesPreset,
    drills: &str,
    steps: &[(Layer, Layer)],
) -> Vec<((Layer, Layer), u32)> {
    let (mut world, library) = board(drills);
    let rules = ruleset_for_world(house, &world);
    let grid = RoutingGrid::from_board(&mut world, &library, &rules, 100_000).expect("a grid");
    let index = |layer| layer_to_index(layer).expect("copper") as u8;
    steps
        .iter()
        .map(|&(from, to)| {
            let (from, to) = (index(from), index(to));
            (
                grid.via_span(from, to),
                grid.via_layers(from, to).count_ones(),
            )
        })
        .collect()
}

#[test]
fn a_house_of_through_holes_gets_through_holes() {
    let steps: Vec<(Layer, Layer)> = (0..4)
        .flat_map(|a| (0..4).map(move |b| (a, b)))
        .filter(|(a, b)| a != b)
        .map(|(a, b)| (index_to_layer(a), index_to_layer(b)))
        .collect();
    let found = drilled(RulesPreset::JlcpcbStandard4Layer, "", &steps);
    for (step, (span, copper)) in steps.iter().zip(found) {
        assert!(
            matches!(span, (TopCopper, BottomCopper) | (BottomCopper, TopCopper)),
            "{step:?} is drilled {span:?}"
        );
        assert_eq!(copper, 4, "a ring on every layer for {step:?}");
    }
}

#[test]
fn a_house_that_drills_every_span_gets_the_step_itself() {
    let steps = [
        (TopCopper, IN1),
        (IN1, TopCopper),
        (IN2, IN1),
        (IN2, BottomCopper),
    ];
    let found = drilled(RulesPreset::PcbWayStandard, "", &steps);
    assert_eq!(found, steps.map(|step| (step, 2)));
}

#[test]
fn a_design_that_lists_its_drills_gets_the_shortest_that_reaches() {
    let listed =
        "        drill Top to Bottom\n        drill Top to Inner2\n        drill Top to Inner1\n";
    let found = drilled(
        RulesPreset::PcbWayStandard,
        listed,
        &[
            (TopCopper, IN1),
            (IN1, TopCopper),
            (TopCopper, IN2),
            (IN2, IN1),
            (IN2, BottomCopper),
        ],
    );
    assert_eq!(
        found,
        [
            ((TopCopper, IN1), 2),
            ((IN1, TopCopper), 2),
            ((TopCopper, IN2), 3),
            ((IN2, TopCopper), 3),
            ((TopCopper, BottomCopper), 4),
        ]
    );
}

/// Routes the board and counts its vias and what `via-span` says of them.
fn routed(house: RulesPreset, drills: &str) -> (Vec<(Layer, Layer)>, usize) {
    let (mut world, library) = board(drills);
    let rules = ruleset_for_world(house, &world);
    let result = route_board(&mut world, &library, &rules, &AutorouteConfig::default());
    assert!(
        result.routes.iter().any(|s| matches!(s.layer, Inner(_))),
        "the strip sends the net inside"
    );
    let vias = result
        .vias
        .iter()
        .map(|via| (via.start_layer, via.end_layer))
        .collect();
    cypcb_router::apply_routes(&mut world, &result);
    let design = DesignRules::from_constraints(rules.constraints_for_net(0));
    let refused = run_drc(&mut world, &design)
        .violations
        .iter()
        .filter(|v| v.kind == ViolationKind::ViaSpan)
        .count();
    (vias, refused)
}

#[test]
fn a_net_sent_inside_goes_through_holes_the_check_takes() {
    let (vias, refused) = routed(RulesPreset::JlcpcbStandard4Layer, "");
    assert_eq!(vias.len(), 2, "down and up again: {vias:?}");
    assert_eq!(refused, 0, "{vias:?}");
}
