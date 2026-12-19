//! `cypcb route` on a KiCad board fills each pour by the figures of its zone.
//!
//! `cargo test -p cypcb-cli --test route_fills_a_pour_by_what_its_zone_says`
//!
//! The figures stand beside the board the importer returns and not on it, so
//! the command has to put them there. Left out, every pour is filled by the
//! figures of the house, and a pad KiCad leaves open is said to be joined.
//!
//! A board the pour joins whole, with no track in the file, was refused: "The
//! router produced nothing to write".

use std::path::Path;
use std::process::Command;

/// Two GND pads in one pour, which joins its pads as `pads` says.
fn board(pads: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND")
  (footprint "P" (layer "F.Cu") (at 4 5) (property "Reference" "R1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND")))
  (footprint "P" (layer "F.Cu") (at 16 5) (property "Reference" "R2")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND")))
  (gr_rect (start 0 0) (end 20 10) (layer "Edge.Cuts"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads {pads} (clearance 0.2)) (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 20 0) (xy 20 10) (xy 0 10))))
)
"#
    )
}

fn route(board: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["route", "--fast"])
        .arg(board)
        .env("RUST_LOG", "off")
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(output.status.success(), "{said}");
    said
}

#[test]
fn a_zone_that_joins_no_pads_leaves_them_to_a_track() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-zone-says");
    let file = dir.join("poured.kicad_pcb");
    let routed = file.with_extension("routed.kicad_pcb");

    std::fs::write(&file, board("yes")).expect("the scratch directory is writable");
    let said = route(&file);
    assert!(said.contains("nothing to route"), "{said}");
    let text = std::fs::read_to_string(&routed).expect("the copy was written");
    assert_eq!(text, board("yes"), "nothing to lay, so the file is a copy");

    std::fs::write(&file, board("no")).expect("the scratch directory is writable");
    let said = route(&file);
    let text = std::fs::read_to_string(&routed).unwrap_or_else(|e| panic!("{e}: {said}"));
    assert!(text.contains("(segment"), "{text}");
}
