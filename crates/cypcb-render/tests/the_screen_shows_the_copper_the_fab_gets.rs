//! What the viewer draws for a copper pour must be what the fabricator is sent.
//!
//! A zone as written is a rectangle. The copper made from it is that rectangle
//! minus the clearance around every other piece of copper on the layer. The
//! exporter has always sent the second one; the snapshot the viewer draws from
//! carried no zones at all, so the screen showed a bare rectangle - or nothing.
//! That hides exactly the mistakes a pour causes: a plane swallowing a pad, an
//! island cut off from the net it is supposed to be.
//!
//! These tests hold the two to the same geometry.

use cypcb_core::pour_shape::{convex_contains, twice_area};
use cypcb_core::{Nm, Point, Rect};
use cypcb_render::PcbEngine;

/// A board with a pad in the middle of a pour that is on another net.
const SOURCE: &str = r#"
board pour_test {
    size 20mm x 20mm
    layers 2
}

footprint PAD1 {
    description "one square pad"
    courtyard 2mm x 2mm

    pad 1 rect at 0mm, 0mm size 1mm x 1mm
}

component R1 resistor "PAD1" {
    value "10k"
    at 10mm, 10mm
}

net VCC {
    R1.1
}

zone gnd {
    bounds 5mm, 5mm to 15mm, 15mm
    layer top
    net GND
}
"#;

/// Load the source and hand back the pours the viewer would draw.
fn pours(source: &str) -> Vec<serde_json::Value> {
    let mut engine = PcbEngine::new();
    let errors = engine.load_source(source);
    assert!(errors.is_empty(), "source did not load: {errors}");

    let snapshot: serde_json::Value =
        serde_json::from_str(&engine.get_snapshot()).expect("snapshot is JSON");
    snapshot
        .get("pours")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default()
}

/// Every piece of copper the viewer is given for its pours, by its corners:
/// the rectangles and the convex pieces.
fn pieces(pours: &[serde_json::Value]) -> Vec<Vec<Point>> {
    let whole = |v: &serde_json::Value| Nm(v.as_i64().expect("a number"));
    let mut pieces = Vec::new();
    for pour in pours {
        for rect in pour["rects"].as_array().expect("rectangles") {
            let (low, high) = (
                Point::new(whole(&rect[0]), whole(&rect[1])),
                Point::new(whole(&rect[2]), whole(&rect[3])),
            );
            pieces.push(Rect::new(low, high).corners().to_vec());
        }
        for ring in pour["polygons"].as_array().into_iter().flatten() {
            let corners = ring.as_array().expect("corners").iter();
            pieces.push(
                corners
                    .map(|c| Point::new(whole(&c[0]), whole(&c[1])))
                    .collect(),
            );
        }
    }
    pieces
}

#[test]
fn the_snapshot_carries_the_pour_as_copper_not_as_its_outline() {
    let pours = pours(SOURCE);
    assert_eq!(pours.len(), 1, "one zone on one layer is one pour");

    let pieces = pieces(&pours);
    assert!(
        pieces.len() > 1,
        "a pad cut out of the middle splits the plane into several pieces, got {}",
        pieces.len()
    );

    // The pad is on VCC and the pour is on GND, so no copper may cover it.
    let pad = Point::from_mm(10.0, 10.0);
    for piece in &pieces {
        assert!(
            !convex_contains(piece, pad),
            "the plane covers a pad on another net: {piece:?}"
        );
    }
}

#[test]
fn the_viewer_and_the_gerber_are_given_the_same_pieces() {
    // The exporter emits one Gerber region per piece, so counting `G36`
    // in the top copper file counts the same geometry the snapshot carries.
    // If either side ever computes its own, this test is what notices.
    let mut engine = PcbEngine::new();
    let loaded = engine.load_source(SOURCE);
    assert!(
        loaded.is_empty(),
        "the board in this test does not load: {loaded}"
    );

    let drawn = pieces(&pours(SOURCE)).len();

    let mut world = cypcb_world::BoardWorld::new();
    let mut library = cypcb_world::footprint::FootprintLibrary::new();
    let parsed = cypcb_parser::parse(SOURCE);
    assert!(
        parsed.errors.is_empty(),
        "the board in this test does not parse: {:?}",
        parsed
            .errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    let synced = cypcb_world::sync_ast_to_world(&parsed.value, SOURCE, &mut world, &mut library);
    assert!(
        synced.errors.is_empty(),
        "the board in this test does not load: {:?}",
        synced
            .errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );

    let gerber = cypcb_export::gerber::copper::export_copper_layer(
        &mut world,
        &library,
        cypcb_world::Layer::TopCopper,
        &cypcb_export::coords::CoordinateFormat::FORMAT_MM_2_6,
        cypcb_export::stamp::Stamp::UNIX_EPOCH,
    )
    .expect("the top copper layer exports");

    let fabricated = gerber.matches("G36*").count();
    assert_eq!(
        drawn, fabricated,
        "the screen draws {drawn} pieces of copper and the fabricator is sent {fabricated}"
    );
}

/// The path the viewer actually takes: the host parses, the engine fills.
///
/// `WasmPcbEngineAdapter.load_source` parses in JavaScript and hands the
/// engine a snapshot, so a zone only reaches the engine if the snapshot
/// carries it. This is that round trip, in the same shape the browser sends.
#[test]
fn a_zone_sent_in_a_snapshot_comes_back_as_filled_copper() {
    let snapshot = serde_json::json!({
        "board": {
            "name": "t",
            "width_nm": 20_000_000i64,
            "height_nm": 20_000_000i64,
            "layer_count": 2
        },
        "components": [],
        "nets": [],
        "violations": [],
        "traces": [],
        "vias": [],
        "ratsnest": [],
        "zones": [{
            "name": "gnd",
            "kind": "pour",
            "layer_mask": 1,
            "net": "GND",
            "bounds": [5_000_000i64, 5_000_000i64, 15_000_000i64, 15_000_000i64]
        }]
    });

    let mut engine = PcbEngine::new();
    let errors = engine.load_snapshot_json(&snapshot.to_string());
    assert!(errors.is_empty(), "the snapshot did not load: {errors}");

    let back: serde_json::Value =
        serde_json::from_str(&engine.get_snapshot()).expect("snapshot is JSON");

    let zones = back["zones"].as_array().expect("the zones come back");
    assert_eq!(zones.len(), 1, "a zone sent in must survive the round trip");
    assert_eq!(zones[0]["net"], "GND");

    let pours = back["pours"].as_array().expect("the pours are computed");
    assert_eq!(pours.len(), 1, "one zone on one layer is one pour");
    let rects = pours[0]["rects"].as_array().expect("rectangles");
    assert_eq!(
        rects.len(),
        1,
        "an empty board leaves the pour whole, got {rects:?}"
    );
    assert_eq!(
        rects[0],
        serde_json::json!([5_000_000i64, 5_000_000i64, 15_000_000i64, 15_000_000i64]),
        "the copper is the zone itself when nothing is in its way"
    );
}

/// Two planes on different nets over the same copper have to reach the panel.
///
/// The viewer takes its violations from the engine on every `get_snapshot`, so
/// a zone rule that fires in Rust should be on screen without anything else
/// being wired. This is the check that it is - the pour is drawn now, and a
/// drawing with no warning beside it is worse than no drawing.
#[test]
fn overlapping_planes_are_reported_to_whoever_holds_the_snapshot() {
    let snapshot = serde_json::json!({
        "board": {
            "name": "t",
            "width_nm": 40_000_000i64,
            "height_nm": 40_000_000i64,
            "layer_count": 2
        },
        "components": [],
        "nets": [],
        "violations": [],
        "traces": [],
        "vias": [],
        "ratsnest": [],
        "zones": [
            {
                "name": "gnd",
                "kind": "pour",
                "layer_mask": 1,
                "net": "GND",
                "bounds": [5_000_000i64, 5_000_000i64, 20_000_000i64, 20_000_000i64]
            },
            {
                "name": "vcc",
                "kind": "pour",
                "layer_mask": 1,
                "net": "VCC",
                "bounds": [15_000_000i64, 5_000_000i64, 30_000_000i64, 20_000_000i64]
            }
        ]
    });

    let mut engine = PcbEngine::new();
    assert!(engine.load_snapshot_json(&snapshot.to_string()).is_empty());

    let back: serde_json::Value =
        serde_json::from_str(&engine.get_snapshot()).expect("snapshot is JSON");
    // Only the overlap: a pour with no pad of its own net under it is also an
    // island, correctly, and this test is about the overlap rule.
    let overlaps = |value: &serde_json::Value| -> usize {
        value["violations"]
            .as_array()
            .expect("violations come back")
            .iter()
            .filter(|v| v["kind"] == "clearance")
            .count()
    };

    assert!(
        overlaps(&back) > 0,
        "a ground plane over a supply plane is a short and nothing said so"
    );

    // And the control, so this is not a test that passes on any board: the
    // same two planes moved apart say nothing.
    let apart = snapshot.to_string().replace(
        "[15000000,5000000,30000000,20000000]",
        "[25000000,5000000,30000000,20000000]",
    );
    let mut engine = PcbEngine::new();
    assert!(engine.load_snapshot_json(&apart).is_empty());
    let back: serde_json::Value =
        serde_json::from_str(&engine.get_snapshot()).expect("snapshot is JSON");
    assert_eq!(
        overlaps(&back),
        0,
        "two planes that do not touch are not a short"
    );
}

/// The same board, told which house is making it.
fn for_fab(name: &str) -> String {
    SOURCE.replace("    layers 2\n", &format!("    layers 2\n    fab {name}\n"))
}

/// Twice every square nanometre of copper the snapshot carries for its pours.
fn copper_area(source: &str) -> i128 {
    pieces(&pours(source))
        .iter()
        .map(|piece| twice_area(piece).abs())
        .sum()
}

/// The plane a person sees is the plane the house named on the board will pour.
///
/// It was not, until 2026-09-13: `collect_pours` built `PourOptions::default()`,
/// so every board was drawn at 0.3mm whatever it asked for. The exporter and
/// the checker had both been moved off that default already, which left the
/// screen as the one reader still showing a board nobody was being sent.
///
/// Two houses, because one would not catch it - the default happens to sit
/// near the shipped figures, and a single board drawn at the right number
/// cannot be told from one drawn at a constant.
#[test]
fn the_plane_on_screen_is_the_one_the_named_house_will_pour() {
    use cypcb_rules::presets::RulesPreset;

    let standard = RulesPreset::JlcpcbStandard2Layer.constraints();
    let advanced = RulesPreset::JlcpcbAdvanced4Layer.constraints();
    assert_ne!(
        standard.min_copper_pour_clearance, advanced.min_copper_pour_clearance,
        "this test needs two houses that publish different pour clearances; if these two ever \
         agree it passes while measuring nothing"
    );

    let wide = copper_area(&for_fab("jlcpcb_standard_2layer"));
    let narrow = copper_area(&for_fab("jlcpcb_advanced_4layer"));
    eprintln!(
        "pour clearance {:?} draws {wide}, {:?} draws {narrow}, difference {}, in half nm2",
        standard.min_copper_pour_clearance,
        advanced.min_copper_pour_clearance,
        narrow - wide
    );

    assert!(
        narrow > wide,
        "the house that keeps less clearance pours more copper: {narrow} against {wide}"
    );
}
