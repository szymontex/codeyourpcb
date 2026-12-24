//! The mask and paste files open the pads that ask for it, and only those.
//!
//! `cargo test -p cypcb-export --test openings_follow_the_pad_s_layers`
//!
//! Both files chose their pads by the copper: every pad on the top copper got
//! a mask opening, and every surface pad there a print of paste. A pad lists
//! the openings it wants - KiCad writes `(layers "F.Cu" "F.Mask")` for a
//! solder jumper that must not be pasted, and `(layers "F.Cu")` for copper
//! meant to stay under the mask. Measured 2026-12-23 on the 132 KiCad boards
//! the checker is compared on: 1279 sides of a pad on copper list no mask
//! there, on 20 boards, and 497 surface pads list no paste, on 41. And with
//! `kicad-cli` 10.0.6: a through-hole pad listing `*.Paste` is printed on both
//! paste files, one listing only `*.Cu` opens neither mask.

use cypcb_core::{Nm, Point, Rect};
use cypcb_export::coords::CoordinateFormat;
use cypcb_export::gerber::{export_soldermask, export_solderpaste, MaskPasteConfig, Side};
use cypcb_world::components::{
    FootprintRef, Layer, NetConnections, PadShape, Position, RefDes, Rotation, Value,
};
use cypcb_world::footprint::{Footprint, FootprintLibrary, PadDef};
use cypcb_world::BoardWorld;

const FORMAT: CoordinateFormat = CoordinateFormat::FORMAT_MM_2_6;

/// One part at (10, 10): a pad of its own, or a footprint the library has.
fn board(pad: Option<PadDef>, name: &str) -> (BoardWorld, FootprintLibrary) {
    let mut world = BoardWorld::new();
    world.set_board("t".to_string(), (Nm::from_mm(30.0), Nm::from_mm(20.0)), 2);
    let mut library = FootprintLibrary::new();
    if let Some(pad) = pad {
        let body = Rect::from_center_size(Point::ORIGIN, (Nm::from_mm(3.0), Nm::from_mm(3.0)));
        library.register(
            Footprint {
                placement_origin: None,
                name: name.to_string(),
                description: String::new(),
                pads: vec![pad],
                bounds: body,
                courtyard: body,
                silk: Vec::new(),
            }
            .expect_pads_in_courtyard(),
        );
    }
    world.spawn_component(
        RefDes::new("U1"),
        Value::new("v"),
        Position::from_mm(10.0, 10.0),
        Rotation::ZERO,
        FootprintRef::new(name),
        NetConnections::new(),
    );
    world.set_footprints(library.clone());
    (world, library)
}

fn pad(layers: Vec<Layer>, drill: Option<f64>) -> PadDef {
    PadDef {
        hole_offset: None,
        number: "1".to_string(),
        shape: PadShape::Circle,
        position: Point::ORIGIN,
        size: (Nm::from_mm(1.6), Nm::from_mm(1.6)),
        drill: drill.map(Nm::from_mm),
        slot: None,
        layers,
        mask_margin: None,
        paste: Default::default(),
        clearance: None,
        drawn: Vec::new(),
        rotation: Rotation::ZERO,
    }
}

/// Where each flash of a file lands, in millimetres.
fn flashes(file: &str) -> Vec<(f64, f64)> {
    file.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix('X')?.strip_suffix("D03*")?;
            let (x, y) = rest.split_once('Y')?;
            Some((x.parse::<f64>().ok()? / 1e6, y.parse::<f64>().ok()? / 1e6))
        })
        .collect()
}

fn files(world_and_library: (BoardWorld, FootprintLibrary), side: Side) -> (String, String) {
    let (mut world, library) = world_and_library;
    let config = MaskPasteConfig::default();
    let stamp = cypcb_export::stamp::Stamp::UNIX_EPOCH;
    let mask = export_soldermask(&mut world, &library, side, &FORMAT, &config, stamp).unwrap();
    let paste = export_solderpaste(&mut world, &library, side, &FORMAT, &config, stamp).unwrap();
    (mask, paste)
}

#[test]
fn a_pad_on_the_copper_alone_stays_under_the_mask() {
    let (mask, paste) = files(
        board(Some(pad(vec![Layer::TopCopper], None)), "P"),
        Side::Top,
    );
    assert_eq!(flashes(&mask), vec![], "{mask}");
    assert_eq!(flashes(&paste), vec![], "{paste}");
}

#[test]
fn a_jumper_pad_that_lists_no_paste_is_not_printed() {
    let layers = vec![Layer::TopCopper, Layer::TopMask];
    let (mask, paste) = files(board(Some(pad(layers, None)), "P"), Side::Top);
    assert_eq!(flashes(&mask), vec![(10.0, 10.0)], "{mask}");
    assert_eq!(flashes(&paste), vec![], "{paste}");
}

#[test]
fn a_surface_pad_that_lists_both_is_opened_and_printed() {
    // The control: the pads every built-in surface footprint makes.
    let layers = vec![Layer::TopCopper, Layer::TopPaste, Layer::TopMask];
    let (mask, paste) = files(board(Some(pad(layers, None)), "P"), Side::Top);
    assert_eq!(flashes(&mask), vec![(10.0, 10.0)], "{mask}");
    assert_eq!(flashes(&paste), vec![(10.0, 10.0)], "{paste}");
}

#[test]
fn a_built_in_through_hole_part_opens_the_mask_on_both_faces() {
    // AXIAL-300: two pads 7.62mm apart.
    for side in [Side::Top, Side::Bottom] {
        let (mask, paste) = files(board(None, "AXIAL-300"), side);
        assert_eq!(flashes(&mask), vec![(6.19, 10.0), (13.81, 10.0)], "{mask}");
        assert_eq!(flashes(&paste), vec![], "{paste}");
    }
}

#[test]
fn a_drilled_pad_that_lists_paste_is_printed_on_both_faces() {
    let layers = vec![
        Layer::TopCopper,
        Layer::BottomCopper,
        Layer::TopMask,
        Layer::BottomMask,
        Layer::TopPaste,
        Layer::BottomPaste,
    ];
    for side in [Side::Top, Side::Bottom] {
        let (_, paste) = files(board(Some(pad(layers.clone(), Some(1.0))), "P"), side);
        assert_eq!(flashes(&paste), vec![(10.0, 10.0)], "{paste}");
    }
}

#[test]
fn an_unplated_hole_that_lists_the_mask_is_opened_on_both_faces() {
    // KiCad's mounting holes: `np_thru_hole` with `*.Cu *.Mask`, the copper
    // taken off because the hole is not plated. No copper, an opening on each
    // face all the same.
    let layers = vec![Layer::TopMask, Layer::BottomMask];
    for side in [Side::Top, Side::Bottom] {
        let (mask, paste) = files(board(Some(pad(layers.clone(), Some(1.6))), "P"), side);
        assert_eq!(flashes(&mask), vec![(10.0, 10.0)], "{mask}");
        assert_eq!(flashes(&paste), vec![], "{paste}");
    }
}
