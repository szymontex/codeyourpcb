//! A part a design puts on the bottom keeps its pads whole, and a save keeps it.
//!
//! `cargo test -p cypcb-cli --test a_part_written_on_the_bottom_keeps_its_pads`
//!
//! A `side bottom` part stands against a turned-over copy of its footprint.
//! The copy was made without the pads' slots and mask openings, so a slotted
//! pad on the bottom was drilled round and a pad asking for its own opening
//! got the board's. And the writer that sets a part read from KiCad upright
//! must leave such a part alone: it is written against the footprint as the
//! designer wrote it, beside `side bottom`.

use cypcb_core::{Nm, Point};
use cypcb_world::footprint::{Footprint, FootprintLibrary};
use cypcb_world::{sync_ast_to_world, BoardWorld};

const DESIGN: &str = "version 1

board b {
    size 20mm x 20mm
    layers 2
}

footprint F {
    courtyard 8mm x 6mm
    pad 1 rect at 1mm, 0.5mm size 0.6mm x 0.4mm mask 0.3mm
    pad 2 oblong at -2mm, 0mm size 2.4mm x 1.4mm drill 1.6mm x 0.8mm
}

component U1 ic \"F\" {
    at 10mm, 10mm
    side bottom
}
";

fn loaded(source: &str) -> (BoardWorld, FootprintLibrary) {
    let parsed = cypcb_parser::parse(source);
    assert!(parsed.errors.is_empty(), "{:?}\n{source}", parsed.errors);
    let mut world = BoardWorld::new();
    let mut library = FootprintLibrary::new();
    let sync = sync_ast_to_world(&parsed.value, source, &mut world, &mut library);
    assert!(sync.errors.is_empty(), "sync: {:?}", sync.errors);
    (world, library)
}

/// The turned-over copy the bottom part stands against.
fn turned(library: &FootprintLibrary) -> Footprint {
    let (_, footprint) = library
        .iter()
        .find(|(name, _)| name.starts_with("F@"))
        .expect("the bottom part stands against a turned-over copy of F");
    footprint.clone()
}

fn pads(footprint: &Footprint) -> Vec<(String, Point)> {
    footprint
        .pads
        .iter()
        .map(|pad| (pad.number.clone(), pad.position))
        .collect()
}

#[test]
fn the_turned_copy_keeps_the_slot_and_the_mask_opening() {
    let (_, library) = loaded(DESIGN);
    let copy = turned(&library);
    assert_eq!(copy.pads[0].mask_margin, Some(Nm::from_mm(0.3)));
    assert_eq!(
        copy.pads[1].slot,
        Some((Nm::from_mm(1.6), Nm::from_mm(0.8)))
    );
    // Turned over: the pad right of the middle stands left of it.
    assert_eq!(copy.pads[0].position.x, Nm::from_mm(-1.0));
}

#[test]
fn a_save_writes_the_part_against_the_footprint_the_designer_wrote() {
    let (mut world, library) = loaded(DESIGN);
    let written = cypcb_world::dsl::board_as_dsl(&mut world);
    assert!(written.contains("footprint F {"), "{written}");
    assert!(written.contains("side bottom"), "{written}");
    assert!(!written.contains("as-placed"), "{written}");
    assert!(
        written.contains("pad 1 rect at 1.000000mm, 0.500000mm"),
        "the footprint as written, not turned over:\n{written}"
    );
    let (_, again) = loaded(&written);
    assert_eq!(pads(&turned(&again)), pads(&turned(&library)), "{written}");
}
