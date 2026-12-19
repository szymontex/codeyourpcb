//! A net that ends the negotiation on another net's copper is taken back.
//!
//! `cargo test -p cypcb-autoroute --test a_net_on_anothers_copper_is_taken_back`
//!
//! On `esp32_starter` the negotiation between the nets ends without settling:
//! two nets hold one cell, and a connection runs through the zone of a pin and
//! over the pad next to it. Before 2026-10-31 `route --fast` laid all of that
//! as copper and said `Complete`: 22 contacts of copper on copper, among them
//! CC1 on USB_DM at the USB-C connector, where the two pins sit 0.5 mm apart in
//! one 0.627 mm cell.
//!
//! The router now strips each net that holds a cell with a net routed before
//! it, or whose path crosses another net's pad, and routes it again where it
//! may touch nothing. A connection with no such path stays open, and the run
//! says so and says which.
//!
//! The negotiating router is asked here by itself. Since 2026-12-19 `route
//! --fast` runs the one that keeps clear, and
//! `what_route_ships_touches_nothing` in `cypcb-cli` holds what it lays there.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_drc::presets::DesignRules;
use cypcb_drc::{preset_for_world, ruleset_for_world, run_drc, ViolationKind};
use cypcb_router::apply_routes;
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

/// What the router logs, kept to be read.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("one writer").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Routed {
    said: String,
    contacts: Vec<String>,
}

fn route_once() -> Routed {
    let (mut world, library) = design("tests/fixtures/benchmark/esp32_starter.cypcb");
    let preset = preset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
    let rules = ruleset_for_world(preset, &world);
    let log = Log::default();
    let sink = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing_subscriber::filter::LevelFilter::INFO)
        .with_writer(move || sink.clone())
        .finish();
    let result = tracing::subscriber::with_default(subscriber, || {
        route_board(&mut world, &library, &rules, &AutorouteConfig::default())
    });
    apply_routes(&mut world, &result);
    world.rebuild_spatial_index_from_library(&library);
    let judge = DesignRules::from_constraints(&preset.constraints());
    let contacts = run_drc(&mut world, &judge)
        .violations
        .into_iter()
        .filter(|v| v.kind == ViolationKind::Clearance && v.message.contains(" 0.00mm actual"))
        .map(|v| v.message)
        .collect();
    let said = String::from_utf8(log.0.lock().expect("written").clone()).expect("a text log");
    let left = format!("{:?}", result.status);
    Routed {
        said: format!("{said}{left}"),
        contacts,
    }
}

#[test]
fn cc1_no_longer_lies_on_usb_dm() {
    let routed = route_once();
    let on_each_other: Vec<&String> = routed
        .contacts
        .iter()
        .filter(|m| m.contains("'CC1'") && m.contains("'USB_DM'"))
        .collect();
    assert!(
        on_each_other.is_empty(),
        "CC1 and USB_DM touch again: {on_each_other:?}"
    );
}

#[test]
fn the_contacts_fall_and_none_is_between_two_traces() {
    let routed = route_once();
    // 22 on 2026-10-30, 9 of them between two traces. 10 since 2026-10-31,
    // none between two traces; what is left is a trace or a via against a pad.
    assert_eq!(
        routed.contacts.len(),
        10,
        "the contacts of copper on copper: {:#?}",
        routed.contacts
    );
    let between_traces = routed
        .contacts
        .iter()
        .filter(|m| m.starts_with("trace") && m.contains("↔ trace"))
        .count();
    assert_eq!(between_traces, 0, "{:#?}", routed.contacts);
}

#[test]
fn every_net_taken_back_is_said_with_where_and_what_came_of_it() {
    let routed = route_once();
    let said = &routed.said;
    // USB_DM holds a cell with USB_DP and has no path that touches nothing.
    assert!(
        said.contains("Net stripped") && said.contains("net=USB_DM"),
        "the run does not say USB_DM was taken back:\n{said}"
    );
    assert!(
        said.contains("holds the cell with USB_DP"),
        "the run does not say why:\n{said}"
    );
    assert!(
        said.contains("Stripped net routed again") && said.contains("unrouted connections left"),
        "the run does not say what came of it:\n{said}"
    );
    assert!(
        said.contains("routed on tier 1"),
        "no net found a path that touches nothing, where four did:\n{said}"
    );
    assert!(
        said.contains("Partial"),
        "a connection left open has to be said at the end:\n{said}"
    );
}
