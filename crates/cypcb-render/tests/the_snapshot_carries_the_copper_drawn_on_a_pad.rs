//! The copper drawn on a pad has to reach the screen, not only the files.
//!
//! `cargo test -p cypcb-render --test the_snapshot_carries_the_copper_drawn_on_a_pad`
//!
//! A custom pad is an anchor and the copper drawn beside it. The gerbers carry
//! both and the pour keeps its distance from both, but the snapshot - the
//! whole of what the browser knows about a board - carried the anchor alone,
//! so a solder jumper's 3mm half moon was drawn as its 0.3mm anchor square.
//! The pieces travel in the footprint's frame with y up, the pad's own turn
//! already taken up, as the pad's sides do.

use cypcb_render::{ComponentInfo, PadInfo, PcbEngine};

/// One custom pad as it stands and one turned 90 degrees, each with a bar, a
/// line and a dot drawn on it, and a plain pad beside them.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user))
  (net 0 "") (net 1 "A")
  (footprint "JUMPER" (layer "F.Cu") (at 10 10)
    (property "Reference" "U1")
    (pad "1" smd custom (at 1 0.5) (size 0.3 0.3) (layers "F.Cu" "F.Mask") (net 1 "A")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0 -0.2) (xy 3 -0.2) (xy 3 0.2) (xy 0 0.2)) (width 0) (fill yes))
        (gr_line (start 0 0) (end 0 2) (width 0.2))
        (gr_circle (center -1 0) (end -0.75 0) (width 0) (fill yes))))
    (pad "2" smd custom (at 6 0.5 90) (size 0.3 0.3) (layers "F.Cu" "F.Mask") (net 1 "A")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_line (start 0 0) (end 0 2) (width 0.2))))
    (pad "3" smd rect (at 9 0.5) (size 0.5 0.5) (layers "F.Cu" "F.Mask") (net 1 "A")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#;

fn parts(json: &str) -> Vec<ComponentInfo> {
    let snapshot: serde_json::Value = serde_json::from_str(json).expect("the snapshot is JSON");
    serde_json::from_value(snapshot["components"].clone()).expect("the parts read")
}

fn pad<'a>(part: &'a ComponentInfo, number: &str) -> &'a PadInfo {
    part.pads
        .iter()
        .find(|pad| pad.number == number)
        .unwrap_or_else(|| panic!("pad {number} is in the snapshot"))
}

/// A piece's core measured from its pad's middle, in nanometres, y up.
fn from_the_pad(pad: &PadInfo, piece: usize) -> Vec<[i64; 2]> {
    pad.drawn[piece]
        .core
        .iter()
        .map(|[x, y]| [x - pad.x_nm, y - pad.y_nm])
        .collect()
}

fn loaded() -> ComponentInfo {
    let mut engine = PcbEngine::new();
    let report = engine.load_kicad(BOARD);
    assert!(
        !report.to_lowercase().contains("error"),
        "the board loads: {report}"
    );
    parts(&engine.get_snapshot())
        .into_iter()
        .find(|part| part.refdes == "U1")
        .expect("U1 is in the snapshot")
}

#[test]
fn every_piece_drawn_on_a_pad_reaches_the_browser() {
    let part = loaded();
    let pad = pad(&part, "1");
    assert_eq!(
        pad.drawn.len(),
        3,
        "the bar, the line and the dot: {:?}",
        pad.drawn
    );

    // The bar: four corners, nothing grown round them.
    assert_eq!(pad.drawn[0].core.len(), 4, "{:?}", pad.drawn[0]);
    assert_eq!(pad.drawn[0].radius_nm, 0);
    let mut xs: Vec<i64> = from_the_pad(pad, 0).iter().map(|c| c[0]).collect();
    xs.sort();
    assert_eq!(xs, [0, 0, 3_000_000, 3_000_000]);

    // The line runs down the page in KiCad, which is y down: in the
    // footprint's frame it runs 2mm down from the pad's middle.
    assert_eq!(from_the_pad(pad, 1), [[0, 0], [0, -2_000_000]]);
    assert_eq!(pad.drawn[1].radius_nm, 100_000, "half the line's width");

    // The dot: its centre, grown by its radius.
    assert_eq!(from_the_pad(pad, 2), [[-1_000_000, 0]]);
    assert_eq!(pad.drawn[2].radius_nm, 250_000);
}

#[test]
fn a_turned_pad_sends_its_pieces_turned() {
    // KiCad turns a pad counterclockwise on the page: the line that ran down
    // from the pad's middle runs to the right of it once the pad is turned 90.
    let part = loaded();
    let pad = pad(&part, "2");
    assert_eq!(from_the_pad(pad, 0), [[0, 0], [2_000_000, 0]]);
}

#[test]
fn a_pad_with_nothing_drawn_sends_nothing() {
    let mut engine = PcbEngine::new();
    engine.load_kicad(BOARD);
    let json = engine.get_snapshot();
    let part = parts(&json)
        .into_iter()
        .find(|part| part.refdes == "U1")
        .expect("U1 is in the snapshot");
    assert!(pad(&part, "3").drawn.is_empty());
    // Left out of the JSON, so a snapshot from before reads the same.
    assert_eq!(
        json.matches("\"drawn\"").count(),
        2,
        "only the two custom pads"
    );
}

#[test]
fn the_pieces_a_design_draws_reach_the_browser() {
    let mut engine = PcbEngine::new();
    let error = engine.load_source(
        r#"version 1

board drawn {
    size 30mm x 20mm
    layers 2
}

footprint JUMPER_HALF {
    courtyard 4mm x 3mm at 1.5mm, 0mm
    pad 1 rect at 0mm, 0mm size 0.3mm x 0.3mm {
        fill 0mm, -0.2mm to 3mm, -0.2mm to 3mm, 0.2mm to 0mm, 0.2mm
        line 0mm, 0mm to 0mm, 1mm width 0.2mm
        dot -0.5mm, 0mm radius 0.25mm
    }
}

component J1 "JUMPER_HALF" {
    at 10mm, 10mm
}
"#,
    );
    assert!(error.is_empty(), "{error}");
    let part = parts(&engine.get_snapshot())
        .into_iter()
        .find(|part| part.refdes == "J1")
        .expect("J1 is in the snapshot");
    let pad = pad(&part, "1");
    assert_eq!(pad.drawn.len(), 3, "{:?}", pad.drawn);
    assert_eq!(from_the_pad(pad, 1), [[0, 0], [0, 1_000_000]]);
    assert_eq!(from_the_pad(pad, 2), [[-500_000, 0]]);
}
