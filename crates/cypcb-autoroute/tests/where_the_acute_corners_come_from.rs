//! Which stage of the router draws copper meeting copper below a right angle.
//!
//! `cargo test -p cypcb-autoroute --test where_the_acute_corners_come_from -- --nocapture`
//!
//! The `acute-angle` rule landed on 2026-09-11 and its first finding was about
//! this router rather than about a user's board: every benchmark fixture comes
//! out of it with corners a fabricator is told not to draw. The counts were
//! known per board - led_blink 1, stm32_breakout 18, multi_ic 56,
//! shift_driver 12, qfp_fanout 100, plane_board 8 - and not per stage, so
//! there was nothing to fix yet.
//!
//! Four stages can produce one: the grid search, `postprocess` turning cells
//! into segments, `smooth_routes`, and `optimize_vias`, which is the only one
//! that joins two points that were never neighbours on the grid.
//!
//! This measures through `route_board`, the entry point a user presses, and
//! not through `route_with_debug`: that one assembles its own pipeline out of
//! the same parts - no parameter clamping and no repair pass - so a number
//! taken from it describes the instrument.

use std::path::Path;

use cypcb_autoroute::{route_board, AutorouteConfig};
use cypcb_drc::{preset_for_world, ruleset_for_world, run_drc, DesignRules, ViolationKind};
use cypcb_kicad::parse_kicad_pcb;
use cypcb_router::apply_routes;

/// Every benchmark fixture, in the order the ratchet table lists them.
const FIXTURES: &[&str] = &[
    "led_blink.kicad_pcb",
    "stm32_breakout.kicad_pcb",
    "multi_ic.kicad_pcb",
    "shift_driver.kicad_pcb",
    "qfp_fanout.kicad_pcb",
    "plane_board.kicad_pcb",
];

fn fixture_path(filename: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/benchmark")
        .join(filename)
}

/// What one run of the router leaves behind, as the rule reads it.
struct Run {
    acute: usize,
    routes: usize,
    vias: usize,
    /// Every acute junction's angle, to one decimal, in the order reported.
    ///
    /// This is the measurement that separates the grid from the stages after
    /// it. The search steps in eight directions and `simplify_path` merges
    /// only collinear steps, so a junction inherited from the grid can hold
    /// exactly one of five angles - 180, 135, 90, 45 or 0 - and only the last
    /// two are acute. Any other value had to come from a stage that joins two
    /// points which were never neighbours on the grid.
    angles: Vec<String>,
    /// Junctions the rule reports without an angle, because copper ends in
    /// the middle of its own trace and the rule does not compute that angle.
    /// Each one is a report, not a measured acute corner.
    not_computed: Vec<String>,
}

/// Route one fixture and count what the rule says about the copper.
fn routed(fixture: &str, smoothing: bool) -> Run {
    let parsed = parse_kicad_pcb(&fixture_path(fixture))
        .unwrap_or_else(|e| panic!("failed to parse {fixture}: {e:?}"));
    let mut world = parsed.world;
    let library = parsed.library;
    let preset = preset_for_world(
        cypcb_rules::presets::RulesPreset::JlcpcbStandard2Layer,
        &world,
    );
    let rules = ruleset_for_world(preset, &world);

    let config = AutorouteConfig {
        smoothing,
        ..AutorouteConfig::default()
    };
    let result = route_board(&mut world, &library, &rules, &config);
    let routes = result.route_count();
    let vias = result.vias.len();

    apply_routes(&mut world, &result);
    world.rebuild_spatial_index_from_library(&library);

    let report = run_drc(
        &mut world,
        &DesignRules::from_constraints(&preset.constraints()),
    );
    let acute: Vec<_> = report
        .violations
        .iter()
        .filter(|violation| violation.kind == ViolationKind::AcidTrap)
        .collect();

    // The rule states the angle in its message and nowhere else: an angle is
    // not a length, so `actual` and `required` are deliberately empty on this
    // kind. Copper drawn over itself says so in words instead of a number.
    let angles = acute
        .iter()
        .map(|violation| {
            violation
                .message
                .split(" degrees")
                .next()
                .and_then(|head| head.rsplit(' ').next())
                .filter(|_| violation.message.contains(" degrees"))
                .unwrap_or("drawn over itself")
                .to_string()
        })
        .collect();

    let not_computed = acute
        .iter()
        .filter(|violation| violation.message.contains("not computed"))
        .map(|violation| violation.message.clone())
        .collect();

    Run {
        acute: acute.len(),
        routes,
        vias,
        angles,
        not_computed,
    }
}

#[test]
fn the_smoother_is_not_where_they_come_from() {
    // Measured 2026-09-11 on all six fixtures. Every board that draws an acute
    // corner draws it with the smoother switched off, so the copper arrives
    // bent from the search and `smooth_routes` inherits it. It is not neutral
    // either, and the direction is the opposite of the accusation: it removes
    // corners on three boards (23 -> 18, 64 -> 56, 14 -> 12), leaves two
    // unchanged, and adds three on qfp_fanout (97 -> 100). Measured again
    // 2026-09-23, after `optimize_vias` stopped joining pairs across other
    // nets' copper: 23 -> 18, 62 -> 54, 14 -> 12, and 98 -> 101 - the same
    // shape, two corners fewer on multi_ic in both columns.
    //
    // Every figure above was taken on the boards as the KiCad reader then read
    // them, a mirror image of the files. Read the right way up (2026-09-25):
    //
    //   board           on  off   not computed on / off
    //   led_blink        1    0   1 / 0
    //   stm32_breakout  24   30   4 / 3
    //   multi_ic        65   71   6 / 6
    //   shift_driver    11   14   2 / 2
    //   qfp_fanout      59   58   2 / 2
    //   plane_board      6    6   0 / 0
    //
    // Since two pads of one net whose copper touches are one piece
    // (2026-09-27), the router no longer routes between U5.2 and U5.3, J2.4
    // and J2.5, or J2.7 and J2.8 on multi_ic, and that board reads 58 / 62
    // with 5 / 4 not computed. The other five boards are unchanged.
    //
    // What it claimed: no board draws a corner with the smoother that it does
    // not draw without it. What the measurement shows: led_blink does - one
    // report with the smoother, none without. That report is not an acute
    // corner. It is `copper ends in the middle of its own trace ... the angle
    // of that junction is not computed`: in `cypcb route --fast` on the same
    // board it is GND at (20.447mm, 15.113mm), a segment starting halfway along
    // another GND segment, the two running (+1, -1) and (+1, +1) - a T at 90
    // degrees. stm32_breakout gains one of the same kind (4 against 3).
    //
    // What it claims now: the smoother is not the source of any corner whose
    // angle is measured, and the boards where it leaves a junction the rule
    // cannot measure are named, so the finding stays in sight until the rule
    // measures a T.
    let mut table = Vec::new();
    for fixture in FIXTURES {
        let on = routed(fixture, true);
        let off = routed(fixture, false);
        println!(
            "{fixture:<26} smoothing on {:>4} acute / {:>4} routes / {:>3} vias   \
             off {:>4} acute / {:>4} routes / {:>3} vias   not computed on {} off {}",
            on.acute,
            on.routes,
            on.vias,
            off.acute,
            off.routes,
            off.vias,
            on.not_computed.len(),
            off.not_computed.len()
        );
        for message in &on.not_computed {
            println!("    on: {message}");
        }
        table.push((*fixture, on, off));
    }

    // The control for the second column: a run that quietly ignored the flag
    // would print `off` numbers that are the `on` numbers, and every
    // assertion below would pass on a measurement that never happened.
    assert!(
        table
            .iter()
            .any(|(_, on, off)| on.acute != off.acute || on.routes != off.routes),
        "switching the smoother off changed nothing on any board, so the \
         second column is not a measurement"
    );

    let measured = |run: &Run| run.acute - run.not_computed.len();
    for (fixture, on, off) in &table {
        assert!(
            measured(on) == 0 || measured(off) > 0,
            "{fixture}: {} acute corners with the smoother and none without it, \
             which would make the smoother the source",
            measured(on)
        );
    }
    let unmeasured_by_smoother: Vec<&str> = table
        .iter()
        .filter(|(_, on, off)| on.not_computed.len() > off.not_computed.len())
        .map(|(fixture, _, _)| *fixture)
        .collect();
    assert_eq!(
        unmeasured_by_smoother,
        // `multi_ic` was the third until 2026-12-19, when its vias became the
        // through holes its house drills and the board came out another one.
        ["led_blink.kicad_pcb", "stm32_breakout.kicad_pcb"],
        "the boards where the smoother leaves more junctions the rule does not \
         measure than the search does"
    );

    // The positive control. Without it a rule that had stopped reporting
    // anything at all would satisfy every assertion above.
    // 195 on 2026-09-11; 194 since 2026-09-23, when the via optimizer's
    // replacement segments stopped crossing other nets and two of multi_ic's
    // corners went with them while qfp_fanout gained one. 166 since
    // 2026-09-25, on the boards read the right way up rather than mirrored.
    // 159 since 2026-09-27, when two pads of one net that touch became one
    // piece and multi_ic stopped routing between them (65 -> 58).
    let total: usize = table.iter().map(|(_, on, _)| on.acute).sum();
    // 116 since 2026-10-31, when a net that ends its negotiation on another
    // net's copper is stripped and routed again: 160 corners became 116 as
    // 1428 segments on qfp_fanout became 1184 and the others fell with them.
    // The floor is the measured 116, with no room.
    assert!(
        total >= 116,
        "the six fixtures drew 116 acute corners between them on 2026-10-31 \
         and this run counted {total}"
    );
}

#[test]
fn every_corner_they_draw_is_one_the_grid_can_hold() {
    // The other half of the answer, and the half that names the stage. Eight
    // directions and a collinear-only merge admit exactly five junction
    // angles, two of them acute: 45 degrees and 0. If every acute corner the
    // router draws is one of those two, no stage after the search invented
    // one - not `optimize_vias`, which is the only one that joins points the
    // grid never made neighbours, and not the smoother's chamfer.
    let mut seen: Vec<String> = Vec::new();
    for fixture in FIXTURES {
        for angle in routed(fixture, true).angles {
            if !seen.contains(&angle) {
                seen.push(angle);
            }
        }
    }
    seen.sort();
    println!("angles drawn: {seen:?}");

    assert!(!seen.is_empty(), "the rule reported nothing to measure");
    for angle in &seen {
        assert!(
            angle == "45.0" || angle == "0.0" || angle == "drawn over itself",
            "a corner at {angle} degrees is not one the grid can step into, \
             so a stage after the search drew it: {seen:?}"
        );
    }
}
