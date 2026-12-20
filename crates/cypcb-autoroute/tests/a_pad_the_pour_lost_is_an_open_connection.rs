//! A pad the copper of its pour does not reach is an open connection.
//!
//! `cargo test -p cypcb-autoroute --test a_pad_the_pour_lost_is_an_open_connection`
//!
//! The router took a pour for its outline: a pad anywhere inside it was joined
//! and nothing was laid to it. KiCad 10.0.6, filling the pours again round the
//! copper of 101 boards this router wrote, found 66 connections open on nets
//! with a pour, and 8 of `issue21746` alone. What is asked here is where the
//! copper of the pour is once its clearance is taken, by the figures the file
//! gives the pour.

use cypcb_autoroute::variant::{default_variant_configs, generate_variants, VariantConfig};
use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_kicad::parse_kicad_pcb_str;
use cypcb_router::types::{RoutingResult, RoutingStatus};
use cypcb_rules::presets::{PresetRuleSet, RulesPreset};
use cypcb_world::components::trace::TraceSource;
use cypcb_world::components::{Islands, Layer, PourFill, PourJoins, SpokesRun};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::BoardWorld;

const PRESET: RulesPreset = RulesPreset::JlcpcbStandard2Layer;

/// How the pour of a board is filled, as KiCad writes it.
const SPOKES: &str = "(connect_pads (clearance 0.2)) (min_thickness 0.2)";

/// Two GND pads at (4, 5) and (16, 5) in a GND pour over the whole of the top,
/// and tracks of SIG from point to point.
fn board(pour: &str, walls: &[[f64; 4]]) -> String {
    let pad = |name: &str, x: f64| {
        format!(
            "(footprint \"P\" (layer \"F.Cu\") (at {x} 5) (property \"Reference\" \"{name}\") \
             (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net 1 \"GND\")))"
        )
    };
    let tracks: String = walls
        .iter()
        .map(|[ax, ay, bx, by]| {
            format!(
                "(segment (start {ax} {ay}) (end {bx} {by}) (width 0.2) (layer \"F.Cu\") (net 2))"
            )
        })
        .collect();
    format!(
        "(kicad_pcb (version 20241229) (general (thickness 1.6)) \
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) \
         (net 0 \"\") (net 1 \"GND\") (net 2 \"SIG\") {} {} \
         (gr_rect (start 0 0) (end 20 10) (layer \"Edge.Cuts\")) {tracks} \
         (zone (net 1) (net_name \"GND\") (layer \"F.Cu\") (hatch edge 0.5) {pour} \
         (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3)) \
         (polygon (pts (xy 0 0) (xy 20 0) (xy 20 10) (xy 0 10)))))",
        pad("R1", 4.0),
        pad("R2", 16.0)
    )
}

fn read(source: &str) -> (BoardWorld, FootprintLibrary) {
    let parsed = parse_kicad_pcb_str(source).expect("the board reads");
    let (mut world, library) = (parsed.world, parsed.library);
    world.set_footprints(library.clone());
    for (pour, fill) in &parsed.pour_fills {
        world.ecs_mut().entity_mut(*pour).insert(*fill);
    }
    if let Some(routes) = &parsed.reference_routes {
        cypcb_router::apply_routes_as(&mut world, routes, TraceSource::Manual);
    }
    world.rebuild_spatial_index_from_library(&library);
    (world, library)
}

fn route(source: &str) -> RoutingResult {
    let (mut world, library) = read(source);
    let rules = PresetRuleSet::new(PRESET);
    route_board(&mut world, &library, &rules, &AutorouteConfig::one_run())
}

/// A track from one edge of the board to the other, halfway between the pads.
const WALL: [[f64; 4]; 1] = [[10.0, 0.4, 10.0, 9.6]];

#[test]
fn a_pour_that_holds_both_pads_needs_no_track() {
    let routed = route(&board(SPOKES, &[]));
    assert_eq!(routed.status, RoutingStatus::Complete);
    assert_eq!((routed.routes.len(), routed.vias.len()), (0, 0));
}

#[test]
fn a_pour_cut_in_two_is_joined_under_the_cut() {
    let routed = route(&board(SPOKES, &WALL));
    assert_eq!(routed.status, RoutingStatus::Complete);
    assert_eq!(routed.vias.len(), 2, "down on one side and up on the other");
    let under = |s: &&cypcb_router::types::RouteSegment| {
        let (a, b) = (s.start.x.to_mm(), s.end.x.to_mm());
        s.layer == Layer::BottomCopper && a.min(b) < 10.0 && a.max(b) > 10.0
    };
    assert_eq!(routed.routes.iter().filter(under).count(), 1);
    // The copper of the pour is used for the rest of the way: the pads are
    // 12 mm apart.
    let laid: f64 = routed
        .routes
        .iter()
        .map(|s| (s.end.x.to_mm() - s.start.x.to_mm()).hypot(s.end.y.to_mm() - s.start.y.to_mm()))
        .sum();
    assert!(laid < 4.0, "{laid} mm of track");
}

/// The same cut with a pour on each side of the board. A via of the file on
/// either side of the cut, with no pad of its own, joins the two pours it
/// stands in, and then nothing is left to lay.
#[test]
fn a_via_of_the_file_joins_the_pours_it_stands_in() {
    let both = board(SPOKES, &WALL).replace(
        "(layer \"F.Cu\") (hatch",
        "(layers \"F.Cu\" \"B.Cu\") (hatch",
    );
    let via = |x: f64| {
        format!("(via (at {x} 8) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1)) ")
    };
    let vias = format!("{}{}(gr_rect", via(8.0), via(12.0));
    for (source, laid) in [(both.replace("(gr_rect", &vias), 0), (both, 2)] {
        let routed = route(&source);
        assert_eq!(routed.status, RoutingStatus::Complete);
        assert_eq!(routed.vias.len(), laid);
        assert_eq!(routed.routes.is_empty(), laid == 0);
    }
}

/// A gap of 1 mm between two tracks lets a pour through that keeps 0.2 mm, and
/// stops one that keeps 0.5 mm or pours nothing narrower than 0.7 mm.
#[test]
fn the_pour_keeps_the_distance_its_file_states() {
    let gap = [[10.0, 0.4, 10.0, 4.4], [10.0, 5.6, 10.0, 9.6]];
    for (pour, passes) in [
        (SPOKES, true),
        ("(connect_pads (clearance 0.5)) (min_thickness 0.2)", false),
        ("(connect_pads (clearance 0.2)) (min_thickness 0.7)", false),
    ] {
        let routed = route(&board(pour, &gap));
        assert_eq!(routed.status, RoutingStatus::Complete, "{pour}");
        // A track is narrower than both, so one goes through where it does not.
        assert_eq!(routed.routes.is_empty(), passes, "{pour}");
    }
}

/// `(connect_pads no ...)` leaves the pads of the net out of the pour.
#[test]
fn a_pour_that_joins_no_pads_leaves_them_to_the_tracks() {
    let pour = "(connect_pads no (clearance 0.2)) (min_thickness 0.2)";
    let routed = route(&board(pour, &[]));
    assert_eq!(routed.status, RoutingStatus::Complete);
    let reaches = |x: f64| {
        let near = |p: cypcb_core::Point| (p.x.to_mm() - x).abs() < 0.5;
        routed.routes.iter().any(|s| near(s.start) || near(s.end))
    };
    assert!(reaches(4.0) && reaches(16.0), "{:?}", routed.routes);
}

/// A short track of SIG 1.1 mm from the second pad, in the way of a spoke that
/// runs at `degrees` as KiCad counts them, and one at each quarter of a turn
/// from it.
fn in_the_way_at(degrees: f64) -> [[f64; 4]; 4] {
    [0.0, 90.0, 180.0, 270.0].map(|quarter| {
        let (sin, cos) = (degrees + quarter).to_radians().sin_cos();
        let (x, y) = (16.0 + 1.1 * cos, 5.0 - 1.1 * sin);
        [
            x - 0.01 * sin,
            y - 0.01 * cos,
            x + 0.01 * sin,
            y + 0.01 * cos,
        ]
    })
}

/// Whether the pour alone joins the two pads when each is `pad`.
fn held(pour: &str, pad: &str, walls: &[[f64; 4]]) -> bool {
    const SQUARE: &str = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\")";
    let source = board(pour, walls);
    assert_eq!(source.matches(SQUARE).count(), 2);
    let routed = route(&source.replace(SQUARE, pad));
    assert_eq!(routed.status, RoutingStatus::Complete, "{pad}");
    routed.routes.is_empty()
}

/// KiCad lays the spokes of a pad along its sides, and those of a round one at
/// 45 degrees.
#[test]
fn a_spoke_runs_the_way_the_pad_is_turned() {
    let square = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\")";
    let eighth = "(pad \"1\" smd rect (at 0 0 45) (size 1 1) (layers \"F.Cu\")";
    let third = "(pad \"1\" smd rect (at 0 0 30) (size 1 1) (layers \"F.Cu\")";
    let round = "(pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\")";
    for (pad, spokes_at, clear_at) in [
        (square, 0.0, 45.0),
        (eighth, 45.0, 0.0),
        (third, 30.0, -30.0),
        (round, 45.0, 0.0),
    ] {
        assert!(!held(SPOKES, pad, &in_the_way_at(spokes_at)), "{pad}");
        assert!(held(SPOKES, pad, &in_the_way_at(clear_at)), "{pad}");
    }
    // The part is turned and its pad with it, which the file writes on both.
    for (spokes_at, joined) in [(30.0, false), (-30.0, true)] {
        let source = board(SPOKES, &in_the_way_at(spokes_at))
            .replace(square, third)
            .replace(" 5) (property", " 5 30) (property");
        assert_eq!(source.matches(" 5 30) (property").count(), 2);
        assert_eq!(route(&source).routes.is_empty(), joined, "{spokes_at}");
    }
}

/// `(zone_connect ...)` of a pad goes before `(connect_pads ...)` of the zone.
#[test]
fn a_pad_is_joined_the_way_it_states() {
    let smd = "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (zone_connect N)";
    let hole = "(pad \"1\" thru_hole rect (at 0 0) (size 1 1) (drill 0.5) (layers \"F.Cu\") \
                (zone_connect N)";
    let zone = |word: &str| format!("(connect_pads {word} (clearance 0.2)) (min_thickness 0.2)");
    let both = smd.replace("\"F.Cu\"", "\"F.Cu\" \"B.Cu\"");
    // The spokes of a square pad end in these, and solid copper does not.
    let walls = in_the_way_at(0.0);
    for (word, pad, states, joined) in [
        ("yes", smd, "0", false),
        ("yes", smd, "1", false),
        ("no", smd, "2", true),
        ("", smd, "2", true),
        ("no", smd, "3", true),
        ("yes", hole, "3", false),
        ("", both.as_str(), "3", true),
    ] {
        let pad = pad.replace('N', states);
        assert_eq!(held(&zone(word), &pad, &walls), joined, "{word} {pad}");
    }
    assert!(held(
        &zone("yes"),
        &smd.replace("(zone_connect N)", ""),
        &walls
    ));
    // With nothing in the way spokes join a pad, and no copper at all does not.
    for (word, states, joined) in [("no", "1", true), ("", "0", false)] {
        let pad = smd.replace('N', states);
        assert_eq!(held(&zone(word), &pad, &[]), joined, "{word} {pad}");
    }
}

/// A ring of another net round the second pad, too near it for a via.
fn ringed() -> String {
    let (left, right, top, bottom) = (15.2, 16.8, 4.2, 5.8);
    board(
        SPOKES,
        &[
            [left, top, right, top],
            [right, top, right, bottom],
            [right, bottom, left, bottom],
            [left, bottom, left, top],
        ],
    )
}

#[test]
fn a_pad_no_copper_can_reach_is_said_to_be_open() {
    let routed = route(&ringed());
    assert_eq!(routed.status, RoutingStatus::Partial { unrouted_count: 1 });
}

/// The strategies that take the pour for its outline lay nothing here and call
/// it complete. Ranked against one that counts the pad, they won.
#[test]
fn every_variant_is_asked_what_its_pours_hold() {
    let (mut world, library) = read(&ringed());
    let rules = PresetRuleSet::new(PRESET);
    let design = cypcb_drc::DesignRules::from_constraints(&PRESET.constraints());
    let configs: Vec<VariantConfig> = default_variant_configs()
        .into_iter()
        .filter(|config| config.name != "Keeps Clear")
        .take(2)
        .collect();
    let results = generate_variants(&mut world, &library, &rules, &design, &configs);
    assert!(results.len() >= 2);
    for result in results {
        assert_eq!(result.unrouted, 1, "{}", result.name);
    }
}

#[test]
fn what_the_file_says_of_the_fill_is_read() {
    let fill = |pour: &str| {
        let (mut world, _) = read(&board(pour, &[]));
        let mut query = world.ecs_mut().query::<&PourFill>();
        let all: Vec<PourFill> = query.iter(world.ecs()).copied().collect();
        all.first().copied()
    };
    let mm = cypcb_core::Nm::from_mm;
    for (word, joins) in [
        ("", PourJoins::Spokes),
        ("yes", PourJoins::Solid),
        ("no", PourJoins::Nothing),
        ("thru_hole_only", PourJoins::SpokesToDrilled),
    ] {
        let found = fill(&format!(
            "(connect_pads {word} (clearance 0.15)) (min_thickness 0.25)"
        ));
        let stated = PourFill {
            clearance: mm(0.15),
            min_width: mm(0.25),
            thermal_gap: mm(0.3),
            spoke_width: mm(0.3),
            joins,
            spokes: SpokesRun::ByThePad,
            islands: Islands::Removed,
        };
        assert_eq!(found, Some(stated), "{word}");
    }
    assert_eq!(fill("(connect_pads (clearance 0.15))"), None);
}
