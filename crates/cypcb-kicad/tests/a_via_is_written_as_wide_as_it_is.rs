//! A via is written to a KiCad file with the size it has.
//!
//! `cargo test -p cypcb-kicad --test a_via_is_written_as_wide_as_it_is`
//!
//! The writer put `drill * 2` in `(size ...)` from before a placement carried
//! its own diameter, so a 0.45 mm via on a 0.2 mm drill left as 0.4 mm and the
//! checker reported it against the file this project had just written.

use std::collections::HashMap;

use cypcb_core::{Nm, Point};
use cypcb_kicad::writer::append_routing_declaring;
use cypcb_router::types::{RoutingResult, ViaPlacement};
use cypcb_world::{Layer, NetId};

#[test]
fn the_size_in_the_file_is_the_via_s_own() {
    let via = |diameter: f64| {
        ViaPlacement::from_file(
            NetId::new(0),
            Point::from_mm(5.0, 5.0),
            Nm::from_mm(0.2),
            Nm::from_mm(diameter),
            Layer::TopCopper,
            Layer::BottomCopper,
        )
    };
    let routing = RoutingResult::complete(Vec::new(), vec![via(0.45), via(0.4)]);
    let written = append_routing_declaring(
        "(kicad_pcb (version 20221018)\n  (net 1 \"A\")\n)\n",
        &routing,
        &HashMap::from([(NetId::new(0), 1)]),
        (0.0, 0.0),
        &[],
    )
    .expect("the copper is written");
    let sizes: Vec<&str> = written
        .lines()
        .filter(|line| line.contains("(via "))
        .filter_map(|line| line.split("(size ").nth(1)?.split(')').next())
        .collect();
    assert_eq!(sizes, ["0.45", "0.4"]);
}
