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

/// The copper the anchor of a `rect` custom pad carries with `primitive`
/// drawn on it.
fn drawn(primitive: &str) -> Vec<DrawnCopper> {
    let (_, said, drawn) = read_drawn(&format!(
        "(options (clearance outline) (anchor rect)) (primitives {primitive})"
    ));
    assert!(said.is_empty(), "{said:?}");
    drawn
}

fn mm(x: f64, y: f64) -> Point {
    Point::from_mm(x, y)
}

#[test]
fn each_primitive_is_read_as_the_copper_it_draws() {
    use cypcb_core::Nm;

    // A polygon that states no fill is filled.
    assert_eq!(
        drawn("(gr_poly (pts (xy 0 0) (xy 1 0) (xy 1 1)) (width 0))"),
        vec![DrawnCopper::Filled(vec![
            mm(0.0, 0.0),
            mm(1.0, 0.0),
            mm(1.0, -1.0)
        ])]
    );
    // A rectangle is filled only when it says so, and drawn round by its line.
    assert_eq!(
        drawn("(gr_rect (start 0 0) (end 1 0.5) (width 0) (fill yes))"),
        vec![DrawnCopper::Filled(vec![
            mm(0.0, 0.0),
            mm(1.0, 0.0),
            mm(1.0, -0.5),
            mm(0.0, -0.5),
        ])]
    );
    assert_eq!(
        drawn("(gr_rect (start 0 0) (end 1 0.5) (width 0.1))"),
        vec![DrawnCopper::Stroke {
            path: vec![
                mm(0.0, 0.0),
                mm(1.0, 0.0),
                mm(1.0, -0.5),
                mm(0.0, -0.5),
                mm(0.0, 0.0),
            ],
            width: Nm::from_mm(0.1),
        }]
    );
    // A filled circle reaches half its line past its radius.
    assert_eq!(
        drawn("(gr_circle (center 0 0) (end 0.5 0) (width 0.1) (fill yes))"),
        vec![DrawnCopper::Dot {
            centre: mm(0.0, 0.0),
            radius: Nm::from_mm(0.55),
        }]
    );
    // A circle not filled is its ring.
    let ring = drawn("(gr_circle (center 0 0) (end 0.5 0) (width 0.1) (fill none))");
    let [DrawnCopper::Stroke { path, width }] = ring.as_slice() else {
        panic!("one ring: {ring:?}");
    };
    assert_eq!(*width, Nm::from_mm(0.1));
    assert!(path.len() > 8, "{path:?}");
    assert_eq!(path.first(), path.last());
    assert_eq!(path[0], mm(0.5, 0.0));
    // A line and an arc are strokes from their start to their end.
    assert_eq!(
        drawn("(gr_line (start 0 0) (end 1 1) (width 0.2))"),
        vec![DrawnCopper::Stroke {
            path: vec![mm(0.0, 0.0), mm(1.0, -1.0)],
            width: Nm::from_mm(0.2),
        }]
    );
    let arc = drawn("(gr_arc (start 1 0) (mid 0 1) (end -1 0) (width 0.2))");
    let [DrawnCopper::Stroke { path, width }] = arc.as_slice() else {
        panic!("one arc: {arc:?}");
    };
    assert_eq!(*width, Nm::from_mm(0.2));
    assert!(path.len() > 2, "{path:?}");
    let near = |a: Point, b: Point| (a.x.0 - b.x.0).abs() < 1000 && (a.y.0 - b.y.0).abs() < 1000;
    assert!(near(path[0], mm(1.0, 0.0)), "{path:?}");
    assert!(near(*path.last().unwrap(), mm(-1.0, 0.0)), "{path:?}");
    // Every point on the circle through the three or just outside it, where
    // the steps between them keep to the arc, on the side of its middle.
    for p in path {
        let r = ((p.x.0 as f64).powi(2) + (p.y.0 as f64).powi(2)).sqrt();
        assert!((1e6 - 1000.0..1.005e6).contains(&r), "{r} {path:?}");
        assert!(p.y.0 <= 0, "through its middle: {path:?}");
    }
    assert!(path.iter().any(|p| p.y.0 < -990_000), "{path:?}");
}

#[test]
fn two_parts_of_one_name_with_different_drawn_copper_keep_their_own() {
    let text = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (width 0.05))
  (footprint "Lib:SPACER" (layer "F.Cu") (at 10 10)
    (property "Reference" "H1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd custom (at 0 0) (size 5.3 5.3) (layers "F.Cu")
      (options (clearance outline) (anchor rect)) (primitives {DRAWN})))
  (footprint "Lib:SPACER" (layer "F.Cu") (at 20 10)
    (property "Reference" "H2" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd custom (at 0 0) (size 5.3 5.3) (layers "F.Cu")
      (options (clearance outline) (anchor rect)) (primitives))))"#
    );
    let parsed = cypcb_kicad::parse_kicad_pcb_str(&text).expect("the board reads");
    let mut pieces: Vec<usize> = parsed
        .library
        .iter()
        .filter(|(name, _)| name.starts_with("Lib:SPACER"))
        .map(|(_, footprint)| footprint.pads[0].drawn.len())
        .collect();
    pieces.sort_unstable();
    assert_eq!(pieces, vec![0, 1]);
}
