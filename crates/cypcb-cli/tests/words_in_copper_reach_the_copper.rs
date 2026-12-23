//! A KiCad board's words in copper reach the copper, the language and KiCad.
//!
//! `cargo test -p cypcb-cli --test words_in_copper_reach_the_copper`
//!
//! KiCad etches a `gr_text` on a copper layer like a track, and its test
//! boards carry 106 visible ones on 18 boards. The reader dropped every one:
//! the copper files had no letters, a pour ran over the place they stand, and
//! `from-kicad` wrote no word of them. The language now says
//! `copper 0.3mm` in a text block.

use std::path::Path;
use std::process::Command;

/// Words on three copper layers, three that KiCad etches and this model
/// cannot draw where KiCad does, one hidden and one on the legend. The hidden
/// one and the turned one are drawn with the top word's stroke, so either
/// reaching the top copper widens what the test measures there.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (5 "F.SilkS" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 40 30) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
  (gr_text "TOP" (at 10 8) (layer "F.Cu") (effects (font (size 2 2) (thickness 0.3))))
  (gr_text "BOT" (at 30 20) (layer "B.Cu") (effects (font (size 1.5 1.5) (thickness 0.25)) (justify left bottom mirror)))
  (gr_text "IN" (at 20 15) (layer "In1.Cu") (effects (font (size 1 1) (thickness 0.2))))
  (gr_text "HID" (at 35 5) (layer "F.Cu") (hide yes) (effects (font (size 2 2) (thickness 0.3))))
  (gr_text "TURN" (at 20 25 90) (layer "F.Cu") (effects (font (size 2 2) (thickness 0.3))))
  (gr_text "A\nB" (at 5 25) (layer "F.Cu") (effects (font (size 2 2) (thickness 0.3))))
  (gr_text "KO" (at 35 25) (layer "B.Cu" knockout) (effects (font (size 2 2) (thickness 0.25))))
  (gr_text "SILK" (at 20 5) (layer "F.SilkS") (effects (font (size 2 2) (thickness 0.3))))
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

fn board(who: &str, text: &str) -> cypcb_fixtures::ScratchDir {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-copper-words-{who}"));
    std::fs::write(dir.join("w.kicad_pcb"), text).expect("the fixture is writable");
    dir
}

fn gerber(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A stroke's two ends, in millimetres.
type Stroke = ((f64, f64), (f64, f64));

/// Every stroke drawn with a round aperture of `diameter`, in millimetres,
/// outside the regions.
fn strokes(file: &str, diameter: &str) -> Vec<Stroke> {
    let mut codes = Vec::new();
    for line in file.lines() {
        if let Some(rest) = line.strip_prefix("%ADD") {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if rest[digits.len()..] == format!("C,{diameter}*%") {
                codes.push(format!("D{digits}*"));
            }
        }
    }
    let point = |line: &str| {
        let x = line.find('X').expect("an X");
        let y = line.find('Y').expect("a Y");
        let d = line.rfind('D').expect("a D");
        let at = |s: &str| s.parse::<f64>().expect("a number") / 1_000_000.0;
        (at(&line[x + 1..y]), at(&line[y + 1..d]))
    };
    let mut out = Vec::new();
    let (mut on, mut pen, mut region) = (false, None, false);
    for line in file.lines() {
        // A region's edges are not strokes, whatever aperture is selected.
        if line.starts_with("G36") || line.starts_with("G37") {
            region = line.starts_with("G36");
            pen = None;
            continue;
        }
        if region {
            continue;
        }
        if line.starts_with('D') && line.ends_with('*') && !line.contains('X') {
            on = codes.iter().any(|code| code == line);
            continue;
        }
        if line.starts_with('X') && line.ends_with("D02*") {
            pen = Some(point(line));
        } else if line.starts_with('X') && line.ends_with("D01*") {
            let to = point(line);
            if let (true, Some(from)) = (on, pen) {
                out.push((from, to));
            }
            pen = Some(to);
        }
    }
    out
}

/// The box the strokes' centre lines span: left, bottom, right, top.
fn extent(strokes: &[Stroke]) -> (f64, f64, f64, f64) {
    assert!(!strokes.is_empty(), "no strokes");
    let mut box_ = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(a, b) in strokes {
        for (x, y) in [a, b] {
            box_ = (box_.0.min(x), box_.1.min(y), box_.2.max(x), box_.3.max(y));
        }
    }
    box_
}

fn near(got: (f64, f64, f64, f64), want: (f64, f64, f64, f64)) {
    let off = [
        got.0 - want.0,
        got.1 - want.1,
        got.2 - want.2,
        got.3 - want.3,
    ];
    assert!(
        off.iter().all(|d| d.abs() < 0.001),
        "got {got:?}, want {want:?}"
    );
}

#[test]
fn a_boards_words_in_copper_are_etched_where_kicad_puts_them() {
    let dir = board("etched", BOARD);
    run(&dir, &["export", "w.kicad_pcb", "-o", "out"]);
    // Sheet y 8 is board y 22 on a board 30 tall. `TOP` at 2 mm is three
    // glyph boxes of 1.2 mm and two gaps of 0.42 mm: 4.44 mm, centred on x 10.
    let top = gerber(&dir.join("out/gerber/w-F_Cu.gbr"));
    near(
        extent(&strokes(&top, "0.300000")),
        (7.78, 21.0, 12.22, 23.0),
    );
    // `justify left bottom mirror`: read from below, so the word runs left
    // from the anchor at (30, 20), and stands on it - board y 10.
    let bottom = gerber(&dir.join("out/gerber/w-B_Cu.gbr"));
    near(
        extent(&strokes(&bottom, "0.250000")),
        (26.67, 10.0, 30.0, 11.5),
    );
    // `IN` at 1 mm: 1.41 mm of boxes centred on x 20, the I drawn from 0.2 of its box.
    let inner = gerber(&dir.join("out/gerber/w-In1_Cu.gbr"));
    near(
        extent(&strokes(&inner, "0.200000")),
        (19.415, 14.5, 20.705, 15.5),
    );
    let second = gerber(&dir.join("out/gerber/w-In2_Cu.gbr"));
    assert!(strokes(&second, "0.200000").is_empty(), "{second}");
}

#[test]
fn a_word_kicad_etches_and_this_cannot_draw_is_named() {
    let dir = board("named", BOARD);
    let said = run(&dir, &["from-kicad", "w.kicad_pcb", "-o", "w.cypcb"]);
    assert!(
        said.contains(
            "3 text(s) on copper not read: 1 knocked out of a filled box, \
             1 on more than one line, 1 turned"
        ),
        "{said}"
    );
    // The words it did read are said in copper, not moved to the legend.
    assert!(!said.contains("written on the top legend"), "{said}");
    let exported = run(&dir, &["export", "w.kicad_pcb", "-o", "out"]);
    assert!(
        exported.contains("3 text(s) on copper not read"),
        "{exported}"
    );
    let design = gerber(&dir.join("w.cypcb"));
    for word in ["HID", "TURN", "KO", "SILK"] {
        assert!(
            !design.contains(&format!("\"{word}\"")),
            "{word} in:\n{design}"
        );
    }
}

/// The block the design writes for `word`, its lines trimmed.
fn block(design: &str, word: &str) -> Vec<String> {
    let start = design
        .find(&format!("text \"{word}\" {{"))
        .unwrap_or_else(|| panic!("no {word} in:\n{design}"));
    design[start..]
        .lines()
        .skip(1)
        .take_while(|line| line.trim() != "}")
        .map(|line| line.trim().to_string())
        .collect()
}

#[test]
fn from_kicad_writes_the_words_in_copper_and_they_export_the_same() {
    let dir = board("saved", BOARD);
    run(&dir, &["from-kicad", "w.kicad_pcb", "-o", "w.cypcb"]);
    let design = gerber(&dir.join("w.cypcb"));
    assert_eq!(
        block(&design, "TOP"),
        [
            "at 10.000000mm, 22.000000mm",
            "layer top",
            "height 2.000000mm",
            "copper 0.300000mm"
        ]
    );
    assert_eq!(
        block(&design, "BOT"),
        [
            "at 28.335000mm, 10.750000mm",
            "layer bottom",
            "height 1.500000mm",
            "copper 0.250000mm"
        ]
    );
    assert_eq!(
        block(&design, "IN"),
        [
            "at 20.000000mm, 15.000000mm",
            "layer inner1",
            "height 1.000000mm",
            "copper 0.200000mm"
        ]
    );
    run(&dir, &["export", "w.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "w.cypcb", "-o", "design"]);
    for (file, diameter) in [
        ("w-F_Cu.gbr", "0.300000"),
        ("w-B_Cu.gbr", "0.250000"),
        ("w-In1_Cu.gbr", "0.200000"),
    ] {
        let from_board = strokes(&gerber(&dir.join("board/gerber").join(file)), diameter);
        assert!(!from_board.is_empty(), "{file}");
        assert_eq!(
            from_board,
            strokes(&gerber(&dir.join("design/gerber").join(file)), diameter),
            "{file}"
        );
    }
}

#[test]
fn to_kicad_writes_each_word_on_its_copper() {
    let dir = board("kicad", BOARD);
    run(&dir, &["from-kicad", "w.kicad_pcb", "-o", "w.cypcb"]);
    run(&dir, &["to-kicad", "w.cypcb", "-o", "back.kicad_pcb"]);
    let back = gerber(&dir.join("back.kicad_pcb"));
    for (word, layer, thickness) in [
        ("TOP", "F.Cu", "(thickness 0.3)"),
        ("BOT", "B.Cu", "(thickness 0.25)"),
        ("IN", "In1.Cu", "(thickness 0.2)"),
    ] {
        let line = back
            .lines()
            .find(|line| line.contains(&format!("(gr_text \"{word}\"")))
            .unwrap_or_else(|| panic!("no {word} in:\n{back}"));
        assert!(line.contains(&format!("(layer \"{layer}\")")), "{line}");
        assert!(line.contains(thickness), "{line}");
    }
    run(&dir, &["from-kicad", "back.kicad_pcb", "-o", "again.cypcb"]);
    let design = gerber(&dir.join("w.cypcb"));
    let again = gerber(&dir.join("again.cypcb"));
    for word in ["TOP", "BOT", "IN"] {
        assert_eq!(block(&design, word), block(&again, word), "{word}");
    }
}

/// The corners of every region the file fills.
fn regions(file: &str) -> Vec<Vec<(f64, f64)>> {
    let mut out = Vec::new();
    let mut ring: Option<Vec<(f64, f64)>> = None;
    for line in file.lines() {
        if line.starts_with("G36") {
            ring = Some(Vec::new());
        } else if line.starts_with("G37") {
            out.extend(ring.take());
        } else if let (Some(ring), true) = (ring.as_mut(), line.starts_with('X')) {
            let x = line.find('X').expect("an X");
            let y = line.find('Y').expect("a Y");
            let d = line.rfind('D').expect("a D");
            let at = |s: &str| s.parse::<f64>().expect("a number") / 1_000_000.0;
            ring.push((at(&line[x + 1..y]), at(&line[y + 1..d])));
        }
    }
    out
}

fn inside(ring: &[(f64, f64)], (x, y): (f64, f64)) -> bool {
    let mut odd = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a.1 > y) != (b.1 > y) && x < a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            odd = !odd;
        }
    }
    odd
}

#[test]
fn a_pour_keeps_clear_of_words_in_copper() {
    let poured = BOARD.replace(
        "  (gr_rect",
        r#"  (net 1 "GND")
  (zone (net 1) (net_name "GND") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads (clearance 0.5)) (min_thickness 0.25)
    (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
    (polygon (pts (xy 1 1) (xy 39 1) (xy 39 29) (xy 1 29))))
  (footprint "TP" (layer "F.Cu") (at 3 3)
    (property "Reference" "TP1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask") (net 1 "GND")))
  (gr_rect"#,
    );
    let dir = board("poured", &poured);
    run(&dir, &["export", "w.kicad_pcb", "-o", "out"]);
    let top = gerber(&dir.join("out/gerber/w-F_Cu.gbr"));
    let filled = regions(&top);
    assert!(!filled.is_empty(), "the pour is filled:\n{top}");
    let letters = strokes(&top, "0.300000");
    assert!(!letters.is_empty(), "{top}");
    for &(a, b) in &letters {
        let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        for ring in &filled {
            assert!(!inside(ring, middle), "a pour covers {middle:?}");
        }
    }
}

#[test]
fn a_design_says_words_in_copper_and_names_a_layer_that_is_not_copper() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-copper-words-design");
    let design = r#"board w {
    size 40mm x 30mm
    layers 2
}

text "TOP" {
    at 10mm, 22mm
    layer top
    height 2mm
    copper 0.3mm
}
"#;
    std::fs::write(dir.join("w.cypcb"), design).expect("the fixture is writable");
    run(&dir, &["export", "w.cypcb", "-o", "out"]);
    let top = gerber(&dir.join("out/gerber/w-F_Cu.gbr"));
    near(
        extent(&strokes(&top, "0.300000")),
        (7.78, 21.0, 12.22, 23.0),
    );
    let silk = gerber(&dir.join("out/gerber/w-F_SilkS.gbr"));
    assert!(!silk.contains("D01*"), "{silk}");

    std::fs::write(
        dir.join("bad.cypcb"),
        design.replace("layer top", "layer legend"),
    )
    .expect("the fixture is writable");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["export", "bad.cypcb", "-o", "bad"])
        .current_dir(&dir)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stdout).to_string()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{said}");
    assert!(said.contains("unknown layer: 'legend'"), "{said}");
}
