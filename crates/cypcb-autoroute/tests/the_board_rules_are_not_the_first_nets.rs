//! The board's rules are the board's, and not the class of its first net.
//!
//! `cargo test -p cypcb-autoroute --test the_board_rules_are_not_the_first_nets`
//!
//! The negotiating router and the A* router read the board's clearance, edge
//! clearance, hole spacing, least width and grid pitch from net 0, and net 0 is
//! the first net of a design. Where that net has a class, every net was routed
//! by it: on `esp32_starter`, whose first net is 0.5mm wide, the negotiating
//! router left 17 connections open, and on `mains-sequencer`, whose first net
//! is a mains net that asks 3mm, the A* router left 19. Both ask
//! `RoutingRuleSet::board_constraints` now, which no net's class reaches.

use std::path::Path;

use cypcb_autoroute::strategy::StrategyKind;
use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_core::Nm;
use cypcb_drc::{preset_for_world, ruleset_for_world};
use cypcb_router::RoutingStatus;
use cypcb_rules::presets::RulesPreset;
use cypcb_rules::RoutingRuleSet;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{sync_ast_to_world, BoardWorld};

/// The design at `path`, routed by `strategy`: what net 0 asks, and how many
/// connections it left open.
fn routed(path: &str, strategy: StrategyKind) -> (Nm, Nm, usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source = std::fs::read_to_string(root.join(path)).expect("the design reads");
    let parsed = cypcb_parser::parse(&source);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let (mut world, mut library) = (BoardWorld::new(), FootprintLibrary::new());
    let synced = sync_ast_to_world(&parsed.value, &source, &mut world, &mut library);
    assert!(synced.errors.is_empty(), "{:?}", synced.errors);
    world.set_footprints(library.clone());
    world.rebuild_spatial_index_from_library(&library);
    let preset = preset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
    let rules = ruleset_for_world(preset, &world);
    let first = rules.constraints_for_net(0);
    let (width, clearance) = (first.min_trace_width, first.min_clearance);
    let config = AutorouteConfig {
        strategy,
        ..AutorouteConfig::default()
    };
    let result = route_board(&mut world, &library, &rules, &config);
    let open = match result.status {
        RoutingStatus::Partial { unrouted_count } => unrouted_count,
        _ => 0,
    };
    (width, clearance, open)
}

#[test]
fn a_wide_first_net_leaves_the_negotiating_router_its_grid() {
    let (width, _, open) = routed(
        "tests/fixtures/benchmark/esp32_starter.cypcb",
        StrategyKind::PathFinder,
    );
    assert_eq!(width, Nm::from_mm(0.5), "the first net is the wide one");
    // 17 while the board's rules were the first net's.
    assert_eq!(open, 0, "the negotiating router leaves nothing open");
}

#[test]
fn a_mains_first_net_does_not_hold_every_net_to_its_clearance() {
    let (_, clearance, open) = routed(
        "examples/mains-sequencer.cypcb",
        StrategyKind::ImprovedAStar,
    );
    assert_eq!(clearance, Nm::from_mm(3.0), "the first net is a mains net");
    // 19 while the board's rules were the first net's.
    assert!(open <= 4, "the A* router leaves {open} connections open");
}
