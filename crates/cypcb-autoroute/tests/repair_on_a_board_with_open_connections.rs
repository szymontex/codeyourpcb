//! Repair works on a board with connections open, and trades none of them for a short.
//!
//! `cargo test --release -p cypcb-autoroute --test repair_on_a_board_with_open_connections`
//!
//! Since 2026-10-31 the router strips a net that ends its negotiation on another
//! net's copper and leaves a connection open where no path keeps clear. Until
//! the same day repair skipped a board with a connection open. Opened with the
//! ranking alone it routed the stripped nets across other copper again: shorts
//! on `esp32_starter` went 7 -> 12, on `mains-sequencer` 11 -> 61 and on
//! `qfp_fanout` 14 -> 34. Repair now
//! routes such a board again with the strip on and then off, and keeps an
//! attempt only if it opens no connection and no net touches another in more
//! places than before.
//!
//! The variants are asked here without the one that keeps clear, which wins
//! all three of these boards and is never repaired.

use std::path::{Path, PathBuf};

use cypcb_autoroute::variant::{default_variant_configs, generate_variants, KEEPS_CLEAR};
use cypcb_drc::presets::DesignRules;
use cypcb_drc::{preset_for_world, ruleset_for_world, run_drc, shorts, ViolationKind};
use cypcb_router::{apply_routes, RoutingResult};
use cypcb_rules::presets::RulesPreset;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{sync_ast_to_world, BoardWorld};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The board of a `.cypcb` file of the repository.
fn design(path: &str) -> (BoardWorld, FootprintLibrary) {
    let source = std::fs::read_to_string(root().join(path)).expect("the design reads");
    let parsed = cypcb_parser::parse(&source);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let (mut world, mut library) = (BoardWorld::new(), FootprintLibrary::new());
    let synced = sync_ast_to_world(&parsed.value, &source, &mut world, &mut library);
    assert!(synced.errors.is_empty(), "{:?}", synced.errors);
    world.set_footprints(library.clone());
    world.rebuild_spatial_index_from_library(&library);
    (world, library)
}

#[derive(Debug)]
struct Winner {
    repaired: bool,
    unrouted: usize,
    shorts: usize,
    open_pins: usize,
    split_nets: usize,
}

/// The best of the negotiating variants, and what the checker finds on it.
fn best_of(path: &str) -> Winner {
    let (mut world, library) = if path.ends_with(".kicad_pcb") {
        let board = cypcb_kicad::parse_kicad_pcb(&root().join(path)).expect("the board reads");
        let mut world = board.world;
        world.set_footprints(board.library.clone());
        world.rebuild_spatial_index_from_library(&board.library);
        (world, board.library)
    } else {
        design(path)
    };
    let preset = preset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
    let rules = ruleset_for_world(preset, &world);
    let judge = DesignRules::from_constraints(&preset.constraints());
    let mut configs = default_variant_configs();
    configs.retain(|config| config.name != KEEPS_CLEAR);
    let best = generate_variants(&mut world, &library, &rules, &judge, &configs).swap_remove(0);
    let laid = RoutingResult::complete(best.routes, best.vias);
    apply_routes(&mut world, &laid);
    world.rebuild_spatial_index_from_library(&library);
    let found = run_drc(&mut world, &judge).violations;
    let count = |kind| found.iter().filter(|v| v.kind == kind).count();
    Winner {
        repaired: best.repaired,
        unrouted: best.unrouted,
        shorts: shorts(&found),
        open_pins: count(ViolationKind::UnroutedPin),
        split_nets: count(ViolationKind::NetSplit),
    }
}

/// 7 shorts and 10 connections open before repair, 5 and 8 after. Since
/// 2026-12-19 one of the 8 is closed once the winner is chosen, and the shorts
/// stay 5; a second could only be closed by a via 0.12mm from another hole. The
/// winner says it was repaired and still says how many connections it left
/// open.
#[test]
fn esp32_starter_is_repaired_and_says_what_it_left_open() {
    let best = best_of("tests/fixtures/benchmark/esp32_starter.cypcb");
    assert!(best.repaired, "{best:?}");
    assert_eq!((best.unrouted, best.shorts), (7, 5), "{best:?}");
}

/// The attempt repair keeps on `mains-sequencer` touches no net more and opens
/// nothing; the ones that traded a connection for a short are refused.
///
/// Until 2026-12-19 this board, 400mm long, was routed on three times the track
/// pitch because of its length, and held 11 shorts, 63 pins on no copper and 10
/// nets in pieces. On the pitch it holds one short, 62 such pins and no net in
/// pieces. The router's own count of open connections went from 41 to 44 while
/// ten shorts went: it counts what it laid, shorted or not.
#[test]
fn mains_sequencer_is_repaired_and_trades_no_connection_for_a_short() {
    let best = best_of("examples/mains-sequencer.cypcb");
    assert!(best.repaired, "{best:?}");
    assert_eq!(best.unrouted, 44, "{best:?}");
    assert_eq!((best.shorts, best.open_pins, best.split_nets), (1, 62, 0));
}

/// 22 shorts and 6 pins open before repair, 11 and 0 after: the attempt without
/// the strip closed every connection and touched no net more than before.
#[test]
fn stm32_breakout_has_half_the_shorts_and_no_pin_open() {
    let best = best_of("tests/fixtures/benchmark/stm32_breakout.kicad_pcb");
    assert_eq!((best.shorts, best.open_pins), (11, 0), "{best:?}");
}
