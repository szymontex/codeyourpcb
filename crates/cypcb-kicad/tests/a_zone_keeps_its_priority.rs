//! A pour's priority comes from a KiCad file and goes back into one.
//!
//! `cargo test -p cypcb-kicad --test a_zone_keeps_its_priority`
//!
//! KiCad writes `(priority N)` on a zone when it is not 0. The reader dropped
//! it, so a supply island in a ground plane arrived as two pours over the same
//! copper: 30 of the 59 contacts `check` reported on KiCad's One-Air-Max demo.
//! The boards here are written by hand.

use cypcb_kicad::board_writer::write_board;
use cypcb_kicad::pcb_parser::parse_kicad_pcb_str;
use cypcb_world::components::{PourPriority, Zone};
use cypcb_world::BoardWorld;

/// A plane with no priority, an island with one, a ring with one, and a rule
/// area that states one and is not a pour.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "t") (general (thickness 1.6)) (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "VCC") (net 3 "VBAT")
  (gr_rect (start 100 100) (end 140 130) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
  (zone (net 1) (net_name "GND") (layer "B.Cu") (hatch edge 0.5) (fill yes)
    (polygon (pts (xy 101 101) (xy 139 101) (xy 139 129) (xy 101 129))))
  (zone (net 2) (net_name "VCC") (layer "B.Cu") (hatch edge 0.5) (priority 4) (fill yes)
    (polygon (pts (xy 110 110) (xy 120 110) (xy 120 120) (xy 110 120))))
  (zone (net 3) (net_name "VBAT") (layer "B.Cu") (hatch edge 0.5) (priority 9) (fill yes)
    (polygon (pts (xy 125 110) (xy 135 110) (xy 125 120))))
  (zone (net 0) (net_name "") (layer "B.Cu") (hatch edge 0.5) (priority 2)
    (keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed) (copperpour not_allowed) (footprints not_allowed))
    (polygon (pts (xy 102 102) (xy 104 102) (xy 104 104) (xy 102 104))))
)"#;

/// The net and priority of every zone, in the board's order.
fn priorities(world: &mut BoardWorld) -> Vec<(String, Option<u32>)> {
    let rows: Vec<(Option<cypcb_world::NetId>, Option<u32>)> = world
        .all_zones()
        .into_iter()
        .map(|(entity, zone, _): (_, Zone, _)| {
            (
                zone.net,
                world.ecs().get::<PourPriority>(entity).map(|p| p.0),
            )
        })
        .collect();
    rows.into_iter()
        .map(|(net, priority)| {
            let name = net.and_then(|net| world.net_name(net)).unwrap_or("keepout");
            (name.to_string(), priority)
        })
        .collect()
}

#[test]
fn a_priority_is_read_and_written_back() {
    let expected = vec![
        ("GND".to_string(), None),
        ("VCC".to_string(), Some(4)),
        ("VBAT".to_string(), Some(9)),
        ("keepout".to_string(), None),
    ];
    let mut world = parse_kicad_pcb_str(BOARD).expect("reads").world;
    assert_eq!(priorities(&mut world), expected);

    let text = write_board(&mut world, "cypcb");
    assert_eq!(text.matches("(priority ").count(), 2, "{text}");
    let mut again = parse_kicad_pcb_str(&text).expect("reads its own").world;
    assert_eq!(priorities(&mut again), expected);
}
