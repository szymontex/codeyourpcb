//! A net of a KiCad board runs at several widths on one layer, and every
//! command takes each segment at its own.
//!
//! `cargo test -p cypcb-cli --test a_segment_is_as_wide_as_the_file_says`
//!
//! The model held one width per net and layer and, beside it, the width of
//! each segment that differs. The plots and the KiCad writer read the second;
//! the checker, the Gerber writer, the pour filler, the router and the design
//! writer read the first. So a net whose first segment is 1mm was measured and
//! fabricated 1mm wide throughout. Counted on 2026-12-19: 37 of 86 routed
//! KiCad boards mix widths this way, 4420 of their 40718 segments.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Net A as two tracks far apart, 1mm and `thin`, in the order given, and net
/// B running 0.5mm above the second.
fn board(first: f64, second: f64) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts"))
  (segment (start 5 5) (end 15 5) (width {first}) (layer "F.Cu") (net 1))
  (segment (start 5 20) (end 15 20) (width {second}) (layer "F.Cu") (net 1))
  (segment (start 5 20.5) (end 15 20.5) (width 0.2) (layer "F.Cu") (net 2))
)
"#
    )
}

fn cypcb(dir: &Path, args: &[&str]) -> (String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .current_dir(dir)
        .args(args)
        .output()
        .expect("the binary runs");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn summary(dir: &Path, file: &str) -> Value {
    let (said, noted) = cypcb(dir, &["check", "-o", "json", file]);
    let report: Value = serde_json::from_str(&said).unwrap_or_else(|e| panic!("{e}: {noted}"));
    report["summary"].clone()
}

/// The circles the top copper file draws with, in millimetres.
fn circles(dir: &Path, file: &str) -> Vec<f64> {
    let (_, said) = cypcb(dir, &["export", file, "-o", "out", "--force"]);
    let stem = file.split('.').next().expect("a name");
    let path = dir.join(format!("out/gerber/{stem}-F_Cu.gbr"));
    let gerber = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{e}: {said}"));
    let mut found: Vec<f64> = gerber
        .lines()
        .filter_map(|line| line.strip_prefix("%ADD")?.split_once("C,"))
        .filter_map(|(_, rest)| rest.trim_end_matches("*%").parse().ok())
        .collect();
    found.sort_by(f64::total_cmp);
    found
}

#[test]
fn a_thin_track_after_a_wide_one_is_not_a_short() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-width-thin");
    std::fs::write(dir.join("b.kicad_pcb"), board(1.0, 0.2)).expect("writable");
    let found = summary(&dir, "b.kicad_pcb");
    assert_eq!(found["clearance"], Value::Null, "0.3mm apart: {found}");
    assert_eq!(circles(&dir, "b.kicad_pcb"), [0.2, 1.0]);
}

#[test]
fn a_wide_track_after_a_thin_one_is_the_short_it_is() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-width-wide");
    std::fs::write(dir.join("b.kicad_pcb"), board(0.2, 1.0)).expect("writable");
    let found = summary(&dir, "b.kicad_pcb");
    assert_eq!(found["clearance"], 1, "they overlap: {found}");
}

#[test]
fn a_track_too_thin_to_etch_is_found_wherever_it_comes() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-width-etch");
    std::fs::write(dir.join("b.kicad_pcb"), board(1.0, 0.05)).expect("writable");
    assert_eq!(summary(&dir, "b.kicad_pcb")["trace-width"], 1);
}

#[test]
fn the_design_written_from_it_has_a_block_for_each_width() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-width-design");
    std::fs::write(dir.join("b.kicad_pcb"), board(1.0, 0.2)).expect("writable");
    cypcb(&dir, &["from-kicad", "b.kicad_pcb", "-o", "d.cypcb"]);
    let design = std::fs::read_to_string(dir.join("d.cypcb")).expect("the design is written");
    for width in ["width 1.000000mm", "width 0.200000mm"] {
        assert!(design.contains(width), "{width}\n{design}");
    }
    assert_eq!(summary(&dir, "d.cypcb"), summary(&dir, "b.kicad_pcb"));
    assert_eq!(circles(&dir, "d.cypcb"), [0.2, 1.0]);
}

/// 2mm of copper for 2A, with the last 2mm of each end at 0.3mm: too thin for
/// the current anywhere else, and allowed there because the design says so.
const NECKED: &str = r#"version 1
board b {
    size 40mm x 20mm
    layers 2
}
net POWER [current 2A]
trace POWER {
    layer Top
    width 2mm
    neck 0.3mm for 2mm
    path 5mm,10mm -> 35mm,10mm
}
"#;

#[test]
fn a_neck_reaches_the_fabricator_thin() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-width-neck");
    std::fs::write(dir.join("n.cypcb"), NECKED).expect("writable");
    assert_eq!(circles(&dir, "n.cypcb"), [0.3, 2.0]);
}

#[test]
fn a_declared_neck_is_not_asked_to_carry_the_current() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-width-carry");
    std::fs::write(dir.join("n.cypcb"), NECKED).expect("writable");
    assert_eq!(summary(&dir, "n.cypcb")["trace-current"], Value::Null);
    // The same thin copper with no neck to excuse it.
    let plain = NECKED
        .replace("    neck 0.3mm for 2mm\n", "")
        .replace("width 2mm", "width 0.3mm");
    std::fs::write(dir.join("p.cypcb"), plain).expect("writable");
    assert_eq!(summary(&dir, "p.cypcb")["trace-current"], 1);
}

#[test]
fn the_model_and_the_screen_say_which_segment_is_thin() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-width-model");
    std::fs::write(dir.join("n.cypcb"), NECKED).expect("writable");
    let (said, noted) = cypcb(&dir, &["parse", "-o", "json", "n.cypcb"]);
    let model: Value = serde_json::from_str(&said).unwrap_or_else(|e| panic!("{e}: {noted}"));
    let segments = model["traces"][0]["segments"].as_array();
    let told: Vec<i64> = segments
        .unwrap_or_else(|| panic!("segments in {model:#}"))
        .iter()
        .filter_map(|segment| segment["width_nm"].as_i64())
        .collect();
    assert_eq!(told, [300_000, 2_000_000, 300_000]);

    let mut engine = cypcb_render::PcbEngine::new();
    assert_eq!(engine.load_source(NECKED), "");
    let drawn: Vec<Option<f64>> = engine.build_snapshot().traces[0]
        .segments
        .iter()
        .map(|segment| segment.width)
        .collect();
    assert_eq!(drawn, [Some(300_000.0), None, Some(300_000.0)]);
}
