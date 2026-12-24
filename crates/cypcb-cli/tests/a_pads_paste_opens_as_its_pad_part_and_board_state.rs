//! A pad's paste opens as its pad, its part and its board state.
//!
//! `cargo test -p cypcb-cli --test a_pads_paste_opens_as_its_pad_part_and_board_state`
//!
//! KiCad states how far a stencil opening runs past a pad's copper as a
//! distance and as a share of each side: `(solder_paste_margin -0.05)` and
//! `(solder_paste_margin_ratio -0.1)` on a pad, or on a footprint for each of
//! its pads that states none, and `pad_to_paste_clearance` and
//! `pad_to_paste_clearance_ratio` in a board's setup. The KiCad test boards
//! state them 31 times on pads and 155 times on footprints. Nothing read them,
//! so every opening was the copper, or the fabricator's reduction of it.
//!
//! Measured on these boards with `kicad-cli` 10.0.6: each side opens by twice
//! the distance plus twice the share of that side, the distance and the share
//! each taken from the pad, else its part, else the board, and an opening that
//! comes to nothing is left out. A pad with paste and no copper is a stencil
//! window, and it opens at its own size whatever any of them states.

use std::path::Path;
use std::process::Command;

/// Five 1 x 2 mm pads on three parts, on a board asking for -0.05 mm and
/// -10%: the pad's own -0.2 mm, the part's -0.1 mm, the pad's own -20% with
/// the part's -0.1 mm, the board's figures, and the part's -25% with the
/// board's -0.05 mm. And two 0.8 x 1.6 mm stencil windows with no copper on a
/// part asking for -0.1 mm, one of them asking for -0.2 mm itself.
const LAYERED: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (35 "F.Paste" user) (39 "F.Mask" user) (38 "B.Mask" user))
  (setup (pad_to_mask_clearance 0) (pad_to_paste_clearance -0.05) (pad_to_paste_clearance_ratio -0.1))
  (net 0 "")
  (footprint "A" (layer "F.Cu") (at 10 10)
    (solder_paste_margin -0.1)
    (property "Reference" "J1")
    (pad "1" smd rect (at -3 0) (size 1 2) (layers "F.Cu" "F.Paste" "F.Mask") (solder_paste_margin -0.2))
    (pad "2" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Paste" "F.Mask"))
    (pad "3" smd rect (at 3 0) (size 1 2) (layers "F.Cu" "F.Paste" "F.Mask") (solder_paste_margin_ratio -0.2)))
  (footprint "B" (layer "F.Cu") (at 20 10)
    (property "Reference" "J2")
    (pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Paste" "F.Mask")))
  (footprint "C" (layer "F.Cu") (at 25 10)
    (solder_paste_margin_ratio -0.25)
    (property "Reference" "J3")
    (pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Paste" "F.Mask")))
  (footprint "D" (layer "F.Cu") (at 15 15)
    (solder_paste_margin -0.1)
    (property "Reference" "W1")
    (pad "" smd rect (at -2 0) (size 0.8 1.6) (layers "F.Paste") (solder_paste_margin -0.2))
    (pad "" smd rect (at 2 0) (size 0.8 1.6) (layers "F.Paste")))
  (gr_rect (start 0 0) (end 30 20) (layer "Edge.Cuts") (stroke (width 0.05) (type solid)))
)
"#;

/// Round and oblong pads stating their own figures, and a pad drawn in until
/// nothing is left, on a board stating none.
const SHAPES: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user) (35 "F.Paste" user) (39 "F.Mask" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (footprint "A" (layer "F.Cu") (at 10 10)
    (property "Reference" "J1")
    (pad "1" smd circle (at -6 0) (size 1 1) (layers "F.Cu" "F.Paste") (solder_paste_margin -0.1))
    (pad "2" smd circle (at -3 0) (size 1 1) (layers "F.Cu" "F.Paste") (solder_paste_margin_ratio -0.2))
    (pad "3" smd oval (at 0 0) (size 1 2) (layers "F.Cu" "F.Paste") (solder_paste_margin_ratio -0.2))
    (pad "6" smd rect (at 9 0) (size 1 2) (layers "F.Cu" "F.Paste") (solder_paste_margin -0.6)))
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

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The apertures a gerber defines, as written after the D code.
fn apertures(gerber: &str) -> Vec<String> {
    let mut out: Vec<String> = gerber
        .lines()
        .filter_map(|line| line.strip_prefix("%ADD"))
        .map(|rest| {
            rest.trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_end_matches("*%")
                .to_string()
        })
        .collect();
    out.sort();
    out
}

/// How many openings a gerber flashes.
fn flashes(gerber: &str) -> usize {
    gerber.lines().filter(|line| line.ends_with("D03*")).count()
}

fn scratch(who: &str, name: &str, board: &str) -> cypcb_fixtures::ScratchDir {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-paste-margin-{who}"));
    std::fs::write(dir.join(name), board).expect("the fixture is writable");
    dir
}

const LAYERED_OPENINGS: [&str; 6] = [
    "R,0.400000X0.900000",
    "R,0.400000X1.000000",
    "R,0.400000X1.200000",
    "R,0.600000X1.400000",
    "R,0.700000X1.500000",
    "R,0.800000X1.600000",
];

#[test]
fn each_figure_comes_from_the_pad_else_its_part_else_the_board() {
    let dir = scratch("layered", "pp.kicad_pcb", LAYERED);
    run(&dir, &["export", "pp.kicad_pcb", "-o", "out"]);
    let paste = read(&dir.join("out/gerber/pp-F_Paste.gbr"));
    assert_eq!(apertures(&paste), LAYERED_OPENINGS, "{paste}");
    assert_eq!(flashes(&paste), 7, "{paste}");
}

#[test]
fn a_share_grows_each_side_by_its_own_length_and_nothing_left_is_left_out() {
    let dir = scratch("shapes", "pq.kicad_pcb", SHAPES);
    run(&dir, &["export", "pq.kicad_pcb", "-o", "out"]);
    let paste = read(&dir.join("out/gerber/pq-F_Paste.gbr"));
    assert_eq!(
        apertures(&paste),
        ["C,0.600000", "C,0.800000", "O,0.600000X1.200000"],
        "{paste}"
    );
    assert_eq!(flashes(&paste), 3, "{paste}");
}

#[test]
fn the_design_from_kicad_states_them_and_opens_the_same_paste() {
    let dir = scratch("design", "pp.kicad_pcb", LAYERED);
    run(&dir, &["from-kicad", "pp.kicad_pcb", "-o", "pp.cypcb"]);
    let design = read(&dir.join("pp.cypcb"));
    assert!(design.contains("    paste -0.050000mm -10%"), "{design}");
    assert!(design.contains(" paste -0.200000mm"), "{design}");
    run(&dir, &["export", "pp.kicad_pcb", "-o", "board"]);
    run(&dir, &["export", "pp.cypcb", "-o", "design"]);
    let strip = |text: String| {
        text.lines()
            .filter(|line| !line.starts_with("G04 Board:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(
        strip(read(&dir.join("board/gerber/pp-F_Paste.gbr"))),
        strip(read(&dir.join("design/gerber/pp-F_Paste.gbr")))
    );
}

#[test]
fn to_kicad_and_back_keeps_every_opening() {
    let dir = scratch("back", "pp.kicad_pcb", LAYERED);
    run(&dir, &["from-kicad", "pp.kicad_pcb", "-o", "pp.cypcb"]);
    run(&dir, &["to-kicad", "pp.cypcb", "-o", "back.kicad_pcb"]);
    let back = read(&dir.join("back.kicad_pcb"));
    assert!(back.contains("(pad_to_paste_clearance -0.05)"), "{back}");
    assert!(
        back.contains("(pad_to_paste_clearance_ratio -0.1)"),
        "{back}"
    );
    assert!(back.contains("(solder_paste_margin -0.2)"), "{back}");
    run(&dir, &["export", "back.kicad_pcb", "-o", "again"]);
    assert_eq!(
        apertures(&read(&dir.join("again/gerber/back-F_Paste.gbr"))),
        LAYERED_OPENINGS
    );
}

#[test]
fn a_design_states_paste_on_its_board_and_on_a_pad() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-paste-margin-language");
    let design = |board: &str, pad: &str| {
        format!(
            "version 1\n\nboard d {{\n    size 20mm x 20mm\n    layers 2\n{board}}}\n\n\
             footprint TWO {{\n    pad 1 rect at -2mm, 0mm size 1mm x 2mm{pad}\n    \
             pad 2 rect at 2mm, 0mm size 1mm x 2mm\n}}\n\n\
             component J1 connector \"TWO\" {{\n    at 10mm, 10mm\n}}\n"
        )
    };
    std::fs::write(
        dir.join("d.cypcb"),
        design("    paste -0.05mm -10%\n", " paste -20%"),
    )
    .expect("writable");
    run(&dir, &["export", "d.cypcb", "-o", "out"]);
    // The pad's own -20% with the board's -0.05 mm, and the board's figures.
    assert_eq!(
        apertures(&read(&dir.join("out/gerber/d-F_Paste.gbr"))),
        ["R,0.500000X1.100000", "R,0.700000X1.500000"]
    );

    std::fs::write(dir.join("bad.cypcb"), design("    paste\n", "")).expect("writable");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["check", "bad.cypcb"])
        .current_dir(&dir)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stderr).to_string();
    assert!(
        !output.status.success(),
        "paste with no figure is refused: {said}"
    );
}
