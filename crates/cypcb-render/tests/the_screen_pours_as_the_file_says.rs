//! The screen draws a KiCad pour by the figures of its zone.
//!
//! `cargo test -p cypcb-render --test the_screen_pours_as_the_file_says`
//!
//! The ratsnest asked the copper filled by the zone's figures, and the pour on
//! the screen was filled by the house's: a line could run to a pad the drawn
//! copper covers.

use cypcb_render::PcbEngine;

/// A GND pour over the whole top round a SIG pad at (10, 5).
fn board(clearance: f64) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "SIG")
  (footprint "P" (layer "F.Cu") (at 4 5) (property "Reference" "R1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND")))
  (footprint "P" (layer "F.Cu") (at 10 5) (property "Reference" "R2")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "SIG")))
  (gr_rect (start 0 0) (end 20 10) (layer "Edge.Cuts"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads (clearance {clearance})) (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 20 0) (xy 20 10) (xy 0 10))))
)
"#
    )
}

/// The same pour with its corner at (0, 10) cut off, which makes it a polygon
/// and not a rectangle: the two are filled by different code.
fn cut(source: String) -> String {
    let at = "(xy 20 10) (xy 0 10)";
    assert_eq!(source.matches(at).count(), 1);
    source.replace(at, "(xy 20 10) (xy 1 10) (xy 0 9)")
}

#[test]
fn the_pour_on_the_screen_keeps_the_clearance_of_the_zone() {
    for source in [0.2, 0.5]
        .map(board)
        .into_iter()
        .chain([0.2, 0.5].map(|c| cut(board(c))))
    {
        let clearance = if source.contains("(clearance 0.2)") {
            0.2
        } else {
            0.5
        };
        let mut engine = PcbEngine::new();
        let errors = engine.load_kicad(&source);
        assert!(errors.is_empty(), "the board loads: {errors}");
        let snapshot = engine.build_snapshot();
        // The copper stops left of the side of the SIG pad at x = 9.5, and
        // every corner of the gap round the pad stands right of where.
        // Every corner of the copper, of a rectangle as of a convex piece.
        let mut corners: Vec<[i64; 2]> = Vec::new();
        for pour in &snapshot.pours {
            corners.extend(pour.polygons.iter().flatten());
            for &[x0, y0, x1, y1] in &pour.rects {
                corners.extend([[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
            }
        }
        let edge = corners
            .iter()
            .map(|c| (c[0] as f64 / 1e6, c[1] as f64 / 1e6))
            .filter(|(x, y)| (8.0..9.6).contains(x) && (3.5..6.5).contains(y))
            .map(|(x, _)| x)
            .fold(f64::MAX, f64::min);
        let kept = 9.5 - edge;
        assert!((kept - clearance).abs() < 0.005, "{kept} for {clearance}");
    }
}
