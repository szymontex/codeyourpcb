//! Pads drawn with one number are each on the net the file puts them on.
//!
//! `cargo test -p cypcb-cli --test pads_of_one_number_on_several_nets`
//!
//! KiCad puts a net on a pad and this model on a pin name. A mounting hole drawn
//! as four pads numbered `1`, each on a net of its own, came in as four nets with
//! four pads each. `check` called every one unrouted and `route` joined them:
//! 18 shorts on `stonehenge`, a board of KiCad's own tests (found 2026-12-19).

use std::process::Command;

use cypcb_drc::{run_drc, PresetRules, ViolationKind};
use cypcb_rules::presets::RulesPreset;
use cypcb_world::components::NetConnections;
use cypcb_world::BoardWorld;

/// One part with these pads, and a second one for the net `LIVE` to reach.
fn board(pads: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "LIVE") (net 2 "NC_a") (net 3 "NC_b")
  (gr_rect (start 0 0) (end 40 20) (layer "Edge.Cuts") (width 0.05))
  (footprint "Lib:HOLE" (layer "F.Cu") (at 10 10)
    (property "Reference" "H1" (at 0 0) (layer "F.SilkS"))
{pads})
  (footprint "Lib:ONE" (layer "F.Cu") (at 30 10)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "LIVE"))))
"#
    )
}

/// A pad numbered `1` at this x, on this net.
fn pad(x: f64, net: &str) -> String {
    format!(
        r#"    (pad "1" smd circle (at {x} 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") {net})
"#
    )
}

/// Three pads apart, the first two on nets of their own and the last on `LIVE`
/// again with the first.
fn apart() -> String {
    board(
        &[
            pad(-4.0, r#"(net 1 "LIVE")"#),
            pad(0.0, r#"(net 2 "NC_a")"#),
            pad(4.0, r#"(net 1 "LIVE")"#),
            pad(6.0, r#"(net 3 "NC_b")"#),
            pad(8.0, ""),
        ]
        .concat(),
    )
}

fn import(text: &str) -> BoardWorld {
    let parsed = cypcb_kicad::parse_kicad_pcb_str(text).expect("the board reads");
    let mut world = parsed.world;
    world.set_footprints(parsed.library.clone());
    world.rebuild_spatial_index_from_library(&parsed.library);
    world
}

/// The pads of `H1` as they came in: x in mm, name and net.
fn pads_of_the_hole(world: &mut BoardWorld) -> Vec<(i64, String, Option<String>)> {
    let ecs = world.ecs_mut();
    let mut query = ecs.query::<(&cypcb_world::RefDes, &NetConnections)>();
    let nets = query
        .iter(ecs)
        .find(|(refdes, _)| refdes.as_str() == "H1")
        .map(|(_, nets)| nets.clone())
        .expect("the part");
    let name = |number: &str| {
        let net = nets.pin_net(number)?;
        world.net_name(net).map(str::to_string)
    };
    let library = world.footprints();
    let footprint = library
        .iter()
        .find(|(key, _)| key.contains("HOLE"))
        .expect("the footprint")
        .1;
    footprint
        .pads
        .iter()
        .map(|pad| {
            let x = pad.position.x.raw() / 1_000_000;
            (x, pad.number.clone(), name(&pad.number))
        })
        .collect()
}

#[test]
fn each_pad_has_the_net_the_file_gives_it_and_goes_back_with_its_number() {
    let on = |net: &str| Some(net.to_string());
    let expected = vec![
        (-4, "1".to_string(), on("LIVE")),
        (0, "_1_2".to_string(), on("NC_a")),
        (4, "1".to_string(), on("LIVE")),
        (6, "_1_3".to_string(), on("NC_b")),
        (8, "_1_4".to_string(), None),
    ];
    let mut world = import(&apart());
    assert_eq!(pads_of_the_hole(&mut world), expected);

    let written = cypcb_kicad::write_board(&mut world, "test");
    assert_eq!(written.matches("(pad \"1\" smd").count(), 6, "{written}");
    assert!(!written.contains("_1_"), "{written}");
    assert_eq!(pads_of_the_hole(&mut import(&written)), expected);
}

/// Pads on no net keep one name: nothing tells them from each other, and the
/// name is on no net, so the pad that has one must not share it.
#[test]
fn pads_on_no_net_share_a_name_that_no_net_has() {
    let text = board(&[pad(-4.0, ""), pad(0.0, ""), pad(4.0, r#"(net 1 "LIVE")"#)].concat());
    let found = pads_of_the_hole(&mut import(&text));
    assert_eq!(
        found,
        [
            (-4, "1".to_string(), None),
            (0, "1".to_string(), None),
            (4, "_1_2".to_string(), Some("LIVE".to_string())),
        ]
    );
}

fn cypcb(args: &[&std::ffi::OsStr]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .output()
        .expect("the binary runs")
}

/// What `check` finds of these kinds, as kind and message.
fn findings(file: &std::path::Path, kinds: &[&str]) -> Vec<String> {
    let out = cypcb(&[
        "check".as_ref(),
        "-o".as_ref(),
        "json".as_ref(),
        file.as_os_str(),
    ]);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)));
    report["violations"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|v| kinds.contains(&v["kind"].as_str().expect("a kind")))
        .map(|v| format!("{} {}", v["kind"], v["message"]))
        .collect()
}

#[test]
fn saved_in_the_language_it_is_the_same_board() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-one-number-saved");
    let (file, saved) = (dir.join("in.kicad_pcb"), dir.join("out.cypcb"));
    std::fs::write(&file, apart()).expect("the board is writable");
    let out = cypcb(&[
        "from-kicad".as_ref(),
        "-o".as_ref(),
        saved.as_os_str(),
        file.as_os_str(),
    ]);
    assert!(out.status.success(), "{out:?}");
    let kinds = ["unrouted-pin", "unconnected-pin"];
    let found = findings(&file, &kinds);
    assert_eq!(
        found.len(),
        4,
        "three pads on LIVE and one on no net: {found:?}"
    );
    assert_eq!(findings(&saved, &kinds), found);
}

#[test]
fn only_the_net_with_two_pads_is_routed() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-one-number");
    let (file, routed) = (dir.join("in.kicad_pcb"), dir.join("out.kicad_pcb"));
    std::fs::write(&file, apart()).expect("the board is writable");
    let out = cypcb(&[
        "route".as_ref(),
        "--fast".as_ref(),
        "-o".as_ref(),
        routed.as_os_str(),
        file.as_os_str(),
    ]);
    assert!(out.status.success(), "{out:?}");
    let text = std::fs::read_to_string(&routed).expect("the routed board");
    for net in [2, 3] {
        assert!(!text.contains(&format!("(net {net}))")), "{text}");
    }
    let found = findings(&routed, &["clearance", "unrouted-pin", "net-split"]);
    assert!(found.is_empty(), "{found:?}");
}

/// A jack's land with a via pad in it: one pad drawn as two, and KiCad gives
/// each a net of its own when the pin is not connected.
#[test]
fn pads_of_one_number_drawn_over_each_other_are_one_land() {
    let webs = |pads: &[String]| {
        let mut world = import(&board(&pads.concat()));
        let preset = cypcb_drc::preset_for_world(RulesPreset::JlcpcbStandard2Layer, &world);
        run_drc(&mut world, &preset.rules())
            .violations
            .iter()
            .filter(|v| {
                matches!(
                    v.kind,
                    ViolationKind::SolderMaskBridge | ViolationKind::PasteClearance
                )
            })
            .count()
    };
    let (a, b) = (r#"(net 2 "NC_a")"#, r#"(net 3 "NC_b")"#);
    assert_eq!(webs(&[pad(0.0, a), pad(0.4, b)]), 0);
    // The control: the same two lands on two numbers are two pads.
    let second = pad(0.4, b).replace(r#"(pad "1""#, r#"(pad "2""#);
    assert_eq!(webs(&[pad(0.0, a), second]), 2);
    // So are two lands with no number, and one beside another part's `1`.
    let unnamed = |x| pad(x, "").replace(r#"(pad "1""#, r#"(pad """#);
    assert_eq!(webs(&[unnamed(0.0), unnamed(0.4)]), 2);
    assert_eq!(webs(&[pad(19.6, a)]), 2);
}
