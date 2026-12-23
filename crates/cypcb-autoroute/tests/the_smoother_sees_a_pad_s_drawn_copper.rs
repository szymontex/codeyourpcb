//! The pad the smoother keeps a segment on is all of the pad's copper, and so
//! is the pad the pieces of a net, which the router routes between, hold.
//!
//! `cargo test -p cypcb-autoroute --test the_smoother_sees_a_pad_s_drawn_copper`
//!
//! The smoother asks `NetPad` whether a segment it moves still touches its
//! pad. On a `custom` pad that is the anchor and the copper drawn on it: a
//! segment that ends on the drawn bar is on the pad, and one that ends past
//! the bar is not.

use cypcb_core::{Nm, Point};
use cypcb_drc::rules::{copper_pieces, net_pads};
use cypcb_kicad::parse_kicad_pcb_str;
use cypcb_world::components::trace::TraceSource;

/// `U1` at 10,10, a 0.3mm anchor on `A` with a bar drawn 3mm to the right,
/// 0.4mm high.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (footprint "JUMPER" (layer "F.Cu") (at 10 10)
    (property "Reference" "U1")
    (pad "1" smd custom (at 0 0) (size 0.3 0.3) (layers "F.Cu") (net 1 "A")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.2) (xy 3 -0.2) (xy 3 0.2) (xy 0 0.2)) (width 0) (fill yes)))))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts"))
)
"#;

#[test]
fn a_segment_on_the_drawn_bar_touches_the_pad() {
    let parsed = parse_kicad_pcb_str(BOARD).expect("the board reads");
    let (mut world, library) = (parsed.world, parsed.library);
    world.rebuild_spatial_index_from_library(&library);
    let pads = net_pads(&mut world, &library);
    assert_eq!(pads.len(), 1);
    let pad = &pads[0];
    // The board's y runs the other way from the file's; the bar is level with
    // the anchor either way.
    let y = pad.centre.y;
    let at = |x: f64| Point::new(Nm::from_mm(x), y);
    let x = pad.centre.x.to_mm();
    assert_eq!(pad.distance_to(at(x + 2.5), at(x + 4.5)), 0);
    assert!(pad.touched_by(at(x + 2.5), at(x + 4.5), Nm::from_mm(0.1).0));
    // 0.4mm past the end of the bar, and so 0.3mm from it with 0.1mm of width.
    assert!(!pad.touched_by(at(x + 3.4), at(x + 4.5), Nm::from_mm(0.1).0));
    let (low, high) = pad.bounds();
    assert!(
        high.x.0 - low.x.0 >= Nm::from_mm(3.15).0,
        "{low:?} {high:?}"
    );
}

#[test]
fn a_track_left_on_the_drawn_bar_reaches_the_pin() {
    // A track on `A` from the bar to 16,10, joined to nothing else: the piece
    // holds the pin, and the pin is reached.
    let source = BOARD.replace(
        "  (gr_rect",
        "  (segment (start 12.5 10) (end 16 10) (width 0.2) (layer \"F.Cu\") (net 1))\n  (gr_rect",
    );
    let parsed = parse_kicad_pcb_str(&source).expect("the board reads");
    let (mut world, library) = (parsed.world, parsed.library);
    world.set_footprints(library.clone());
    let routes = parsed.reference_routes.as_ref().expect("the track is read");
    cypcb_router::apply_routes_as(&mut world, routes, TraceSource::Manual);
    world.rebuild_spatial_index_from_library(&library);
    let pins: Vec<(String, bool, usize)> = copper_pieces(&mut world)
        .iter()
        .flat_map(|net| &net.pieces)
        .flat_map(|piece| {
            piece
                .pins
                .iter()
                .map(|pin| (pin.label.clone(), pin.reached, piece.segments.len()))
        })
        .collect();
    assert_eq!(pins, vec![("U1.1".to_string(), true, 1)]);
}
