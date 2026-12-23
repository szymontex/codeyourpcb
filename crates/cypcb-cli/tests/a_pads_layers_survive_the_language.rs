//! What a pad is on survives a save and the trip to KiCad.
//!
//! `cargo test -p cypcb-cli --test a_pads_layers_survive_the_language`
//!
//! A surface pad written in the language was copper, paste and mask on its
//! face, and a drilled pad copper and mask; KiCad lists each pad's own. On
//! KiCad's test boards 682 pads are paste alone, 287 copper and mask without
//! paste, 117 copper alone, 533 drilled pads have no mask opening and 33
//! unplated holes are mask alone - and each came back from `from-kicad` as its
//! kind: a test point pasted, a stencil window as copper, an unplated hole
//! plated. `to-kicad` wrote every pad with its kind's layers too. A pad now
//! says `on copper, mask` when it is not what its kind is on.

use std::path::Path;
use std::process::Command;

/// One pad of each kind on a part on the top, and a test point on a part on
/// the bottom.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (39 "F.Mask" user) (38 "B.Mask" user) (35 "F.Paste" user) (34 "B.Paste" user))
  (net 0 "")
  (footprint "MIX" (layer "F.Cu") (at 10 10)
    (property "Reference" "U1")
    (pad "1" smd rect (at -6 0) (size 1 1) (layers "F.Cu" "F.Mask"))
    (pad "2" smd rect (at -4 0) (size 1 1) (layers "F.Paste"))
    (pad "3" smd rect (at -2 0) (size 1 1) (layers "F.Cu"))
    (pad "4" thru_hole circle (at 0 0) (size 1.7 1.7) (drill 1) (layers "*.Cu"))
    (pad "5" np_thru_hole circle (at 3 0) (size 2.7 2.7) (drill 2.7) (layers "*.Mask"))
    (pad "6" thru_hole circle (at 6 0) (size 1.7 1.7) (drill 1) (layers "*.Cu" "*.Mask" "*.Paste"))
    (pad "7" smd rect (at 8 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask"))
    (pad "8" thru_hole circle (at 10 0) (size 1.7 1.7) (drill 1) (layers "*.Cu" "*.Mask")))
  (footprint "TP" (layer "B.Cu") (at 20 15)
    (property "Reference" "TP1")
    (pad "1" smd circle (at 1 0.5) (size 1 1) (layers "B.Cu" "B.Mask")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#;

fn run(dir: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {said}");
    said
}

/// What a file makes, in an order of its own: each flash as its aperture and
/// where it lands, each other line as it is. The design lists its parts in
/// another order than the board, which numbers the apertures differently.
fn read(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut apertures = std::collections::HashMap::new();
    let mut current = String::new();
    let mut out = Vec::new();
    for line in text.lines() {
        if line.starts_with("G04 Board:") || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("%ADD") {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            apertures.insert(digits.clone(), rest[digits.len()..].to_string());
            continue;
        }
        if let Some(code) = line.strip_prefix('D').and_then(|l| l.strip_suffix('*')) {
            if let Some(shape) = apertures.get(code) {
                current = shape.clone();
                continue;
            }
        }
        if line.ends_with("D03*") {
            out.push(format!("{current} {line}"));
        } else {
            out.push(line.to_string());
        }
    }
    out.sort();
    out
}

/// The line of the design that writes pad `number` of footprint `footprint`.
fn pad_line<'a>(design: &'a str, footprint: &str, number: &str) -> &'a str {
    let start = design
        .find(&format!("footprint {footprint} {{"))
        .unwrap_or_else(|| panic!("footprint {footprint} in:\n{design}"));
    design[start..]
        .lines()
        .find(|line| line.starts_with(&format!("    pad {number} ")))
        .unwrap_or_else(|| panic!("pad {number} of {footprint} in:\n{design}"))
}

fn saved(who: &str) -> (cypcb_fixtures::ScratchDir, String, String) {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-pad-layers-{who}"));
    std::fs::write(dir.join("pl.kicad_pcb"), BOARD).expect("the fixture is writable");
    let said = run(&dir, &["from-kicad", "pl.kicad_pcb", "-o", "pl.cypcb"]);
    let design = std::fs::read_to_string(dir.join("pl.cypcb")).expect("the design was written");
    (dir, design, said)
}

#[test]
fn from_kicad_writes_what_each_pad_is_on() {
    let (_, design, said) = saved("words");
    for (number, ending) in [
        ("1", " on copper, mask"),
        ("2", " on paste"),
        ("3", " on copper"),
        ("4", " on copper"),
        ("5", " on mask"),
        ("6", " on copper, mask, paste"),
    ] {
        let line = pad_line(&design, "MIX", number);
        assert!(line.ends_with(ending), "pad {number}: {line}");
    }
    for number in ["7", "8"] {
        assert!(
            !pad_line(&design, "MIX", number).contains(" on "),
            "{design}"
        );
    }
    assert!(
        pad_line(&design, "TP", "1").ends_with(" on copper, mask"),
        "{design}"
    );
    assert!(!said.contains("cannot say"), "{said}");
}

#[test]
fn the_saved_design_exports_the_files_the_board_does() {
    let (dir, _, _) = saved("files");
    run(&dir, &["export", "pl.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "pl.cypcb", "-o", "design"]);
    for file in [
        "gerber/pl-F_Cu.gbr",
        "gerber/pl-B_Cu.gbr",
        "gerber/pl-F_Mask.gbr",
        "gerber/pl-B_Mask.gbr",
        "gerber/pl-F_Paste.gbr",
        "gerber/pl-B_Paste.gbr",
        "drill/pl-PTH.drl",
        "drill/pl-NPTH.drl",
    ] {
        assert_eq!(
            read(&dir.join("board").join(file)),
            read(&dir.join("design").join(file)),
            "{file}"
        );
    }
}

#[test]
fn to_kicad_writes_what_each_pad_is_on() {
    let (dir, design, _) = saved("kicad");
    run(&dir, &["to-kicad", "pl.cypcb", "-o", "back.kicad_pcb"]);
    let back = std::fs::read_to_string(dir.join("back.kicad_pcb")).expect("to-kicad wrote");
    for line in [
        r#"(layers "F.Cu" "F.Mask")"#,
        r#"(layers "F.Paste")"#,
        r#"(layers "F.Cu")"#,
        r#"(layers "*.Cu")"#,
        r#"(layers "*.Cu" "*.Mask" "*.Paste")"#,
        r#"(layers "B.Cu" "B.Mask")"#,
    ] {
        assert!(back.contains(line), "{line} is missing from:\n{back}");
    }
    // The unplated hole goes as KiCad's own kind, open in the mask and with
    // no copper.
    let hole = back
        .lines()
        .find(|line| line.contains("np_thru_hole"))
        .unwrap_or_else(|| panic!("no np_thru_hole in:\n{back}"));
    assert!(hole.contains(r#"(layers "*.Mask")"#), "{hole}");
    run(&dir, &["from-kicad", "back.kicad_pcb", "-o", "again.cypcb"]);
    let again = std::fs::read_to_string(dir.join("again.cypcb")).expect("the design was written");
    for number in ["1", "2", "3", "4", "5", "6", "7", "8"] {
        assert_eq!(
            pad_line(&design, "MIX", number),
            pad_line(&again, "MIX", number)
        );
    }
}

#[test]
fn a_pad_the_language_cannot_say_is_named() {
    // A drilled pad open on one face only: `on mask` opens both.
    let board = BOARD.replace(
        r#"(layers "*.Cu" "*.Mask" "*.Paste")"#,
        r#"(layers "*.Cu" "F.Mask")"#,
    );
    let dir = cypcb_fixtures::scratch_dir("cypcb-pad-layers-unsaid");
    std::fs::write(dir.join("pl.kicad_pcb"), board).expect("the fixture is writable");
    let said = run(&dir, &["from-kicad", "pl.kicad_pcb", "-o", "pl.cypcb"]);
    assert!(
        said.contains("1 pad(s) on a set of layers the language cannot say"),
        "{said}"
    );
    // The nearest it can say is a drilled pad's own: copper and both masks.
    let design = std::fs::read_to_string(dir.join("pl.cypcb")).expect("the design was written");
    let pad = pad_line(&design, "MIX", "6");
    assert!(!pad.contains(" on "), "{pad}");
    assert!(pad.contains("drill"), "{pad}");
}
