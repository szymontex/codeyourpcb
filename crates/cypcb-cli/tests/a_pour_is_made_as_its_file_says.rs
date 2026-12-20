//! What is made of a pour read from KiCad is filled by the figures of its zone.
//!
//! `cargo test -p cypcb-cli --test a_pour_is_made_as_its_file_says`
//!
//! `route` and `check` filled a KiCad pour by the clearance, the gap and the
//! way of joining pads its zone states, and the Gerber, the handoff document
//! and `pour-island` filled the same pour by the figures of the house. A pour
//! was then one shape on the board that was checked and another in the files
//! the fab got.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A GND pour over the whole top, with a GND pad at (4, 5), a SIG pad at
/// (10, 5) and two SIG tracks at x = 14 with 0.8 mm of air between their ends.
fn board(pads: &str, clearance: f64) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "SIG")
  (footprint "P" (layer "F.Cu") (at 4 5) (property "Reference" "R1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND")))
  (footprint "P" (layer "F.Cu") (at 10 5) (property "Reference" "R2")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 2 "SIG")))
  (gr_rect (start 0 0) (end 20 10) (layer "Edge.Cuts"))
  (segment (start 14 0) (end 14 4.5) (width 0.2) (layer "F.Cu") (net 2))
  (segment (start 14 5.5) (end 14 10) (width 0.2) (layer "F.Cu") (net 2))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads {pads} (clearance {clearance})) (min_thickness 0.2)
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

fn cypcb(args: &[&str], board: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .arg(board)
        .env("RUST_LOG", "off")
        .output()
        .expect("the binary runs");
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
}

/// The board written to a scratch directory of its own, and that directory.
fn written(name: &str, source: &str) -> (cypcb_fixtures::ScratchDir, PathBuf) {
    let dir = cypcb_fixtures::scratch_dir(name);
    let file = dir.join("poured.kicad_pcb");
    std::fs::write(&file, source).expect("the board is written");
    (dir, file)
}

/// Every corner of every shape in a Gerber or a handoff document, in mm.
fn corners(text: &str) -> Vec<(f64, f64)> {
    if text.contains("<Polygon>") {
        let value = |line: &str, key: &str| -> Option<f64> {
            let at = line.find(key)? + key.len();
            line[at..].split('"').next()?.parse().ok()
        };
        return text
            .lines()
            .filter(|line| line.contains("<PolyBegin") || line.contains("<PolyStep"))
            .filter_map(|line| Some((value(line, "x=\"")?, value(line, "y=\"")?)))
            .collect();
    }
    let digits = text
        .lines()
        .find_map(|line| line.strip_prefix("%FSLAX"))
        .and_then(|rest| rest[1..2].parse::<i32>().ok())
        .expect("the Gerber states its format");
    let scale = 10f64.powi(digits);
    let number = |s: &str| -> Option<f64> {
        let end = s
            .find(|c: char| !(c.is_ascii_digit() || c == '-'))
            .unwrap_or(s.len());
        Some(s[..end].parse::<f64>().ok()? / scale)
    };
    // A flash of a pad or a via is no corner of the pour.
    text.lines()
        .filter(|line| line.ends_with("D01*") || line.ends_with("D02*"))
        .filter_map(|line| line.strip_prefix('X'))
        .filter_map(|rest| {
            let (x, y) = rest.split_once('Y')?;
            Some((number(x)?, number(y)?))
        })
        .collect()
}

/// Where the copper of the pour stops left of the SIG pad, whose side is at
/// x = 9.5: the clearance is what is left between them. No corner of the pour
/// stands between x = 8 and that edge, and every corner of the gap round the
/// pad stands right of it.
fn clearance_kept(corners: &[(f64, f64)]) -> f64 {
    let edge = corners
        .iter()
        .filter(|(x, y)| (8.0..9.6).contains(x) && (3.5..6.5).contains(y))
        .map(|(x, _)| *x)
        .fold(f64::MAX, f64::min);
    9.5 - edge
}

/// Whether the gap round the GND pad is cut: its left side is at x = 3.5, and
/// the gap is 0.3 mm.
fn gap_cut(corners: &[(f64, f64)]) -> bool {
    corners
        .iter()
        .any(|(x, y)| (x - 3.2).abs() < 0.005 && (4.0..6.0).contains(y))
}

/// `board` with `words` in the zone's `(fill ...)`, where KiCad writes what a
/// zone does with an island.
fn with_islands(source: String, words: &str) -> String {
    let at = "(thermal_bridge_width 0.3)";
    assert_eq!(source.matches(at).count(), 1);
    source.replace(at, &format!("{at} {words}"))
}

/// `board` with no pads stated, at `clearance`, with `words` in its zone and
/// the via beside it when they name it.
fn poured(clearance: f64, words: &str) -> String {
    let source = board("", clearance);
    match words.split_once(VIA) {
        Some((fill, _)) => {
            with_islands(source, fill).replace("  (zone", &format!("  {VIA}\n  (zone"))
        }
        None => with_islands(source, words),
    }
}

fn exported(name: &str, source: &str, handoff: bool) -> Vec<(f64, f64)> {
    let (dir, file) = written(name, source);
    let out = dir.join("out");
    let out_arg = out.to_str().expect("a path in UTF-8");
    let mut args = vec!["export", "-o", out_arg, "--house", "jlcpcb"];
    if handoff {
        args.push("--ipc2581");
    }
    let said = cypcb(&args, &file);
    let made = if handoff {
        out.join("handoff").join("poured.xml")
    } else {
        out.join("gerber").join("poured-F_Cu.gbr")
    };
    let text = std::fs::read_to_string(&made)
        .unwrap_or_else(|e| panic!("{} is readable: {e}\n{said}", made.display()));
    corners(&text)
}

/// A zone that stops at x = 15.2 leaves an island of about 5 mm2 right of the
/// tracks at 0.5 mm. KiCad takes it out after `2` with no area stated, which
/// is 10 mm2, and keeps it below an area of 1 mm2.
#[test]
fn a_zone_that_states_no_least_area_takes_ten_square_millimetres() {
    let narrow = |words: &str| {
        let source = poured(0.5, words);
        let at = "(xy 20 0) (xy 20 10)";
        assert_eq!(source.matches(at).count(), 1);
        source.replace(at, "(xy 15.2 0) (xy 15.2 10)")
    };
    for (words, kept) in [
        ("(island_removal_mode 1)", true),
        ("(island_removal_mode 2)", false),
        ("(island_removal_mode 2) (island_area_min 1)", true),
    ] {
        let found = exported("cypcb-pour-least-area", &narrow(words), false);
        let right = found.iter().any(|(x, _)| *x > 14.5);
        assert_eq!(right, kept, "{words}");
    }
}

#[test]
fn the_gerber_keeps_the_clearance_of_the_zone() {
    for clearance in [0.2, 0.5] {
        for source in [board("", clearance), cut(board("", clearance))] {
            let found = exported("cypcb-pour-gerber", &source, false);
            let kept = clearance_kept(&found);
            assert!((kept - clearance).abs() < 0.005, "{kept} for {clearance}");
        }
    }
}

#[test]
fn the_gerber_joins_the_pads_the_way_the_zone_says() {
    for (pads, cut) in [("", true), ("yes", false)] {
        let found = exported("cypcb-pour-joins", &board(pads, 0.2), false);
        assert_eq!(gap_cut(&found), cut, "connect_pads {pads}");
    }
}

#[test]
fn the_handoff_document_keeps_the_clearance_of_the_zone() {
    for clearance in [0.2, 0.5] {
        for source in [board("", clearance), cut(board("", clearance))] {
            let found = exported("cypcb-pour-handoff", &source, true);
            let kept = clearance_kept(&found);
            assert!((kept - clearance).abs() < 0.005, "{kept} for {clearance}");
        }
    }
}

/// At 0.2 mm the pour goes through the 0.8 mm between the tracks; at 0.5 mm
/// the copper right of them, about 48 mm2, is cut off from the pad. A zone
/// that keeps its islands has one there, and `pour-island` says so.
#[test]
fn pour_island_asks_the_clearance_of_the_zone() {
    let keeps = "(island_removal_mode 1)";
    let held = format!("{keeps} {VIA}");
    for (clearance, words, reported) in [
        (0.2, keeps, false),
        (0.5, keeps, true),
        (0.5, "", false),
        (0.5, held.as_str(), false),
    ] {
        let source = poured(clearance, words);
        for source in [source.clone(), cut(source)] {
            let (_dir, file) = written("cypcb-pour-island", &source);
            let said = cypcb(&["check"], &file);
            let found = said.contains("pour-island");
            assert_eq!(found, reported, "{clearance} {words}\n{said}");
        }
    }
}

/// A GND via in the copper right of the tracks, which joins it to its net.
const VIA: &str = "(via (at 17 5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1))";

/// KiCad takes an island out of a zone that says nothing, keeps it in one that
/// says `1`, and takes it out below the area it states after `2`. Copper a via
/// of its net stands in is no island.
#[test]
fn the_gerber_has_the_islands_the_zone_keeps() {
    for (clearance, words, kept) in [
        (0.2, "", true),
        (0.5, "", false),
        (0.5, "(island_removal_mode 1)", true),
        (0.5, "(island_removal_mode 2) (island_area_min 100)", false),
        (0.5, "(island_removal_mode 2) (island_area_min 10)", true),
        (0.5, VIA, true),
    ] {
        let source = poured(clearance, words);
        for source in [source.clone(), cut(source)] {
            let found = exported("cypcb-pour-islands", &source, false);
            let right = found.iter().any(|(x, _)| *x > 15.0);
            assert_eq!(right, kept, "{clearance} {words}");
        }
    }
}
