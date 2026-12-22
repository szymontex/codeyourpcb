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
//!
//! Until 2026-12-22 the router took the board's track and clearance from the
//! class of the first net, so on `esp32_starter` it routed on the pitch of a
//! 0.5mm power track and on `mains-sequencer` it held every net 3mm from the
//! next. The best variant then left connections open on both, and repair ran
//! on them. Now the best variant leaves none open on either, so a repair with
//! connections open is asked here of one variant by name.

use std::path::{Path, PathBuf};

use cypcb_autoroute::variant::{
    default_variant_configs, generate_variants, VariantResult, KEEPS_CLEAR,
};
use cypcb_drc::presets::DesignRules;
use cypcb_drc::{preset_for_world, ruleset_for_world, run_drc, shorts, ViolationKind};
use cypcb_router::{apply_routes, RoutingResult};
use cypcb_rules::presets::RulesPreset;
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{sync_ast_to_world, BoardWorld};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The board of a `.cypcb` or `.kicad_pcb` file of the repository.
fn board(path: &str) -> (BoardWorld, FootprintLibrary) {
    if path.ends_with(".kicad_pcb") {
        let board = cypcb_kicad::parse_kicad_pcb(&root().join(path)).expect("the board reads");
        let mut world = board.world;
        world.set_footprints(board.library.clone());
        world.rebuild_spatial_index_from_library(&board.library);
        return (world, board.library);
    }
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

#[derive(Debug, PartialEq)]
struct Judged {
    repaired: bool,
    unrouted: usize,
    shorts: usize,
    open_pins: usize,
    split_nets: usize,
}

/// What the checker finds on a routing laid on a fresh copy of the board.
fn judged(path: &str, result: &VariantResult) -> Judged {
    let (mut world, library) = board(path);
    let preset = preset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
    let judge = DesignRules::from_constraints(&preset.constraints());
    let laid = RoutingResult::complete(result.routes.clone(), result.vias.clone());
    apply_routes(&mut world, &laid);
    world.rebuild_spatial_index_from_library(&library);
    let found = run_drc(&mut world, &judge).violations;
    let count = |kind| found.iter().filter(|v| v.kind == kind).count();
    Judged {
        repaired: result.repaired,
        unrouted: result.unrouted,
        shorts: shorts(&found),
        open_pins: count(ViolationKind::UnroutedPin),
        split_nets: count(ViolationKind::NetSplit),
    }
}

/// The best of the negotiating variants, or of the one named, and, when the
/// best is a repair, the routing it repaired.
fn best_of(path: &str, only: Option<&str>) -> (Judged, Option<Judged>) {
    let (mut world, library) = board(path);
    let preset = preset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
    let rules = ruleset_for_world(preset, &world);
    let judge = DesignRules::from_constraints(&preset.constraints());
    let mut configs = default_variant_configs();
    configs
        .retain(|config| config.name != KEEPS_CLEAR && only.is_none_or(|name| config.name == name));
    assert!(!configs.is_empty(), "no variant is named {only:?}");
    let results = generate_variants(&mut world, &library, &rules, &judge, &configs);
    let best = &results[0];
    let before = results
        .iter()
        .find(|result| best.repaired && !result.repaired && result.name == best.name);
    (
        judged(path, best),
        before.map(|result| judged(path, result)),
    )
}

/// 7 connections open and 5 shorts until 2026-12-22. On the board's own rules
/// the best variant closes every connection and leaves 4 shorts, and repair
/// cannot rank ahead of it.
#[test]
fn esp32_starter_leaves_no_connection_open() {
    let (best, _) = best_of("tests/fixtures/benchmark/esp32_starter.cypcb", None);
    let expected = Judged {
        repaired: false,
        unrouted: 0,
        shorts: 4,
        open_pins: 0,
        split_nets: 0,
    };
    assert_eq!(best, expected);
}

/// Guarded Pads leaves 2 connections open on `esp32_starter`. Repair closes one,
/// and the repaired board still says how many it left open.
#[test]
fn esp32_starter_is_repaired_and_says_what_it_left_open() {
    let (best, before) = best_of(
        "tests/fixtures/benchmark/esp32_starter.cypcb",
        Some("PathFinder Guarded Pads"),
    );
    let before = before.expect("the best is a repair");
    assert!(best.repaired, "{best:?}");
    assert_eq!(
        (before.unrouted, best.unrouted),
        (2, 1),
        "{before:?} {best:?}"
    );
    assert!(best.shorts <= before.shorts, "{before:?} {best:?}");
}

/// Priced Via Rings leaves 5 connections open on `mains-sequencer`. Repair
/// closes 3 of them and lays no short for any. The checker finds the 2 left
/// open as 2 pins on no copper, and no net in pieces.
#[test]
fn mains_sequencer_is_repaired_and_trades_no_connection_for_a_short() {
    let (best, before) = best_of(
        "examples/mains-sequencer.cypcb",
        Some("PathFinder Priced Via Rings"),
    );
    let before = before.expect("the best is a repair");
    assert!(best.repaired, "{best:?}");
    assert_eq!(
        (before.unrouted, best.unrouted),
        (5, 2),
        "{before:?} {best:?}"
    );
    assert_eq!(best.shorts, 0, "{best:?}");
    assert_eq!((best.open_pins, best.split_nets), (2, 0), "{best:?}");
}

/// Until 2026-12-19 this board, 400mm long, was routed on three times the track
/// pitch because of its length, and held 11 shorts, 63 pins on no copper and 10
/// nets in pieces; until 2026-12-22, 1 short, 62 such pins and 44 connections
/// open. On the board's own rules the best variant touches nothing and leaves
/// nothing open.
#[test]
fn mains_sequencer_touches_nothing_and_leaves_nothing_open() {
    let (best, _) = best_of("examples/mains-sequencer.cypcb", None);
    let expected = Judged {
        repaired: false,
        unrouted: 0,
        shorts: 0,
        open_pins: 0,
        split_nets: 0,
    };
    assert_eq!(best, expected);
}

/// 22 shorts and 6 pins open before repair, 11 and 0 after: the attempt without
/// the strip closed every connection and touched no net more than before.
#[test]
fn stm32_breakout_has_half_the_shorts_and_no_pin_open() {
    let (best, _) = best_of("tests/fixtures/benchmark/stm32_breakout.kicad_pcb", None);
    assert_eq!((best.shorts, best.open_pins), (11, 0), "{best:?}");
}
