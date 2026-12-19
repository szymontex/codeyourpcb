//! A quote inside a KiCad string is part of the string, read and written.
//!
//! `cargo test -p cypcb-kicad --test a_quote_in_a_string_does_not_end_the_board`
//!
//! KiCad writes an inch mark in a part's description as `\"`. Until 2026-12-19
//! the reader ended the string there, and a `)` after it closed the board: what
//! followed was left out, and nothing said so.

use cypcb_kicad::{import_footprint_from_str, parse_kicad_pcb_str, write_board};
use cypcb_world::components::{RefDes, Value};
use cypcb_world::BoardWorld;

/// Two parts, the first described with an inch mark and a bracket after it, and
/// behind them a net with a quote in its name, a track and the outline.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (title_block (title "The \"first\" board"))
  (net 0 "") (net 1 "IN\\OUT\"1)\"")
  (footprint "Lib:HDR_2\"" (layer "F.Cu") (at 5 5)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "0.1\" (2.54)" (at 0 0) (layer "F.Fab"))
    (property "Description" "2.00mm (.079\") Pitch, Shrouded")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "IN\\OUT\"1)\"")))
  (footprint "Lib:HDR_2\"" (layer "F.Cu") (at 15 5)
    (property "Reference" "J2" (at 0 0) (layer "F.SilkS"))
    (property "Value" "plain" (at 0 0) (layer "F.Fab"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "IN\\OUT\"1)\"")))
  (segment (start 5 5) (end 15 5) (width 0.25) (layer "F.Cu") (net 1))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (width 0.05))
)
"#;

/// The parts with their values, the nets and the board's name.
fn said(world: &mut BoardWorld) -> (Vec<(String, String)>, Vec<String>, String) {
    let ecs = world.ecs_mut();
    let mut query = ecs.query::<(&RefDes, &Value)>();
    let mut parts: Vec<_> = query
        .iter(ecs)
        .map(|(refdes, value)| (refdes.as_str().to_string(), value.0.clone()))
        .collect();
    parts.sort();
    let nets = world.nets().map(|(_, name)| name.to_string()).collect();
    let name = world.board_name().expect("a board").to_string();
    (parts, nets, name)
}

#[test]
fn what_follows_the_string_is_on_the_board() {
    let parsed = parse_kicad_pcb_str(BOARD).expect("the board reads");
    let mut world = parsed.world;
    let expected = (
        vec![
            ("J1".to_string(), "0.1\" (2.54)".to_string()),
            ("J2".to_string(), "plain".to_string()),
        ],
        vec!["IN\\OUT\"1)\"".to_string()],
        "The \"first\" board".to_string(),
    );
    assert_eq!(said(&mut world), expected);
    let (size, _) = world.board_info().expect("the outline");
    assert_eq!((size.width.to_mm(), size.height.to_mm()), (30.0, 20.0));
    assert_eq!(parsed.reference_routes.expect("the track").routes.len(), 1);

    // And the same from the file this project writes.
    world.set_footprints(parsed.library.clone());
    let written = write_board(&mut world, "test");
    let mut back = parse_kicad_pcb_str(&written)
        .unwrap_or_else(|e| panic!("{e}\n{written}"))
        .world;
    assert_eq!(said(&mut back), expected, "{written}");
}

#[test]
fn a_footprint_described_in_inches_keeps_its_pads() {
    let footprint = import_footprint_from_str(
        r#"(footprint "HDR" (version 20240108) (generator "pcbnew") (layer "F.Cu")
  (descr "header, 2.00mm (.079\") pitch")
  (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu"))
  (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu")))"#,
    )
    .expect("the footprint reads");
    assert_eq!(footprint.pads.len(), 2);
    assert_eq!(footprint.description, "header, 2.00mm (.079\") pitch");
}
