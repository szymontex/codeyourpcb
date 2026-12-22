//! A `custom` pad is read as its anchor and the copper drawn on it, and named
//! when the drawing holds a primitive the reader has no word for.
//!
//! `cargo test -p cypcb-kicad --test a_custom_pad_is_its_anchor`
//!
//! KiCad's custom pad is a circle or a rectangle, the anchor, with copper drawn
//! on top. Until 2026-12-19 every one was read as the rectangle around it. The
//! mounting pads of `issue14559`, a board of KiCad's own tests, are circles of
//! 5.3mm with nothing drawn, and `check` said six tracks at the corners of the
//! square were shorts. `export` refused the board for it. Until 2026-12-22 the
//! copper drawn on the anchor was left out and named; it is read since.

use cypcb_core::Point;
use cypcb_world::components::PadShape;
use cypcb_world::footprint::DrawnCopper;

/// The shape a pad with this inside it is read as, and what the reader says.
fn read(custom: &str) -> (PadShape, Vec<String>) {
    let (shape, said, _) = read_drawn(custom);
    (shape, said)
}

/// As `read`, with the copper drawn on the anchor.
fn read_drawn(custom: &str) -> (PadShape, Vec<String>, Vec<DrawnCopper>) {
    let text = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (width 0.05))
  (footprint "Lib:SPACER" (layer "F.Cu") (at 10 10)
    (property "Reference" "H1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd custom (at 0 0) (size 5.3 5.3) (layers "F.Cu") {custom})))"#
    );
    let parsed = cypcb_kicad::parse_kicad_pcb_str(&text).expect("the board reads");
    let footprint = parsed.library.get("Lib:SPACER").expect("the footprint");
    (
        footprint.pads[0].shape,
        parsed.metadata.pad_approximations.clone(),
        footprint.pads[0].drawn.clone(),
    )
}

const BOX: &str = "(gr_bbox (start 0 0) (end 0 0) (width 0.000001) (fill none))";
const SPOKE: &str = "(gr_vector (start 0 0) (end 1 1) (width 0.1))";
const DRAWN: &str = "(gr_poly (pts (xy 0 0) (xy 4 0) (xy 4 1)) (width 0) (fill yes))";
/// A curve, which the reader has no word for.
const CURVE: &str = "(gr_curve (pts (xy 0 0) (xy 1 1) (xy 2 1) (xy 3 0)) (width 0.1))";

#[test]
fn an_anchor_with_nothing_drawn_on_it_is_the_whole_pad() {
    for (anchor, shape) in [("circle", PadShape::Circle), ("rect", PadShape::Rect)] {
        let options = format!("(options (clearance outline) (anchor {anchor}))");
        for primitives in ["", BOX, SPOKE] {
            let (read_as, said) = read(&format!("{options} (primitives {primitives})"));
            assert_eq!(read_as, shape);
            assert!(said.is_empty(), "{said:?}");
        }
    }
}

#[test]
fn copper_drawn_on_the_anchor_is_read_with_it() {
    for (anchor, shape) in [("circle", PadShape::Circle), ("rect", PadShape::Rect)] {
        let (read_as, said, drawn) = read_drawn(&format!(
            "(options (clearance outline) (anchor {anchor})) (primitives {BOX} {DRAWN})"
        ));
        assert_eq!(read_as, shape);
        assert!(said.is_empty(), "{said:?}");
        // The pad's frame runs y up, the file's runs it down.
        assert_eq!(
            drawn,
            vec![DrawnCopper::Filled(vec![
                Point::from_mm(0.0, 0.0),
                Point::from_mm(4.0, 0.0),
                Point::from_mm(4.0, -1.0),
            ])]
        );
    }
}

#[test]
fn a_primitive_the_reader_has_no_word_for_is_named_as_left_out() {
    for (anchor, shape, word) in [
        ("circle", PadShape::Circle, "the circle its"),
        ("rect", PadShape::Rect, "the rectangle its"),
    ] {
        let (read_as, said, drawn) = read_drawn(&format!(
            "(options (clearance outline) (anchor {anchor})) (primitives {DRAWN} {CURVE})"
        ));
        assert_eq!(read_as, shape);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains(word), "{said:?}");
        // What it does read is still copper.
        assert_eq!(drawn.len(), 1, "{drawn:?}");
    }
}

#[test]
fn a_pad_that_states_no_anchor_is_a_rectangle_and_named() {
    let (read_as, said) = read("");
    assert_eq!(read_as, PadShape::Rect);
    assert_eq!(said.len(), 1);
}
