//! A board that needs vias and no track is written like any other.
//!
//! `cargo test -p cypcb-cli --test a_board_joined_by_vias_alone_is_written`
//!
//! A ground pour on each side of a board, and a pad in each: one via joins
//! them. `route` took a result with no track for a result with nothing in it
//! and refused the board, with the via in hand. Before that it took the two
//! pours for joined and said there was nothing to route.

use std::path::Path;
use std::process::Command;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "SIG")
  (footprint "P" (layer "F.Cu") (at 4 5) (property "Reference" "R1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND")))
  (footprint "P" (layer "B.Cu") (at 16 5) (property "Reference" "R2")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu") (net 1 "GND")))
  (gr_rect (start 0 0) (end 20 10) (layer "Edge.Cuts"))
  (via (at 10 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2))
  (zone (net 1) (net_name "GND") (layers "F.Cu" "B.Cu") (hatch edge 0.5)
    (connect_pads yes (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 20 0) (xy 20 10) (xy 0 10))))
)
"#;

fn run(args: &[&str], board: &Path) -> (bool, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .arg(board)
        .env("RUST_LOG", "off")
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stderr).to_string();
    (output.status.success(), said)
}

#[test]
fn one_via_and_no_track_is_written_and_leaves_nothing_to_route() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-vias-alone");
    let board = dir.join("poured.kicad_pcb");
    std::fs::write(&board, BOARD).expect("the scratch directory is writable");

    let (done, said) = run(&["route", "--fast"], &board);
    assert!(done, "{said}");

    let routed = board.with_extension("routed.kicad_pcb");
    let text = std::fs::read_to_string(&routed).expect("the board was written");
    assert_eq!(
        text.matches("(via").count(),
        2,
        "the one of the file and one more:\n{text}"
    );
    assert!(!text.contains("(segment"), "{text}");

    // The router reads its own board and finds every pad joined.
    let (done, said) = run(&["route", "--fast"], &routed);
    assert!(done, "{said}");
    assert!(said.contains("nothing to route"), "{said}");
}
