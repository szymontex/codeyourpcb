//! A pour read from KiCad and saved as a `.cypcb` keeps what its zone states.
//!
//! The zone states its clearance, its least width, its thermal gap and spokes,
//! how its pads are joined and what becomes of an island. `from-kicad` writes
//! them as the words of the pour, `to-kicad` writes the words back as KiCad
//! states them, and `check` fills the saved pour by them as it fills the zone.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A GND pour over a 30 x 12 board, a GND pad at (5, 6), a SIG pad at (12, 6)
/// and two SIG tracks at x = 20 with 0.8 mm of air between their ends. At a
/// clearance of 0.5 mm the copper right of the tracks is cut off from the pad.
fn board(pads: &str, fill: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "SIG")
  (footprint "Q" (layer "F.Cu") (at 5 6) (property "Reference" "J1")
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 1 "GND")))
  (footprint "Q" (layer "F.Cu") (at 12 6) (property "Reference" "J2")
    (pad "1" smd rect (at 0 0) (size 1.2 1.2) (layers "F.Cu") (net 2 "SIG")))
  (gr_rect (start 0 0) (end 30 12) (layer "Edge.Cuts"))
  (segment (start 20 0) (end 20 5.5) (width 0.2) (layer "F.Cu") (net 2))
  (segment (start 20 6.5) (end 20 12) (width 0.2) (layer "F.Cu") (net 2))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (hatch edge 0.5)
    (connect_pads{pads} (clearance 0.5)) (min_thickness 0.22)
    (fill yes (thermal_gap 0.35) (thermal_bridge_width 0.3){fill})
    (polygon (pts (xy 0 0) (xy 30 0) (xy 30 12) (xy 0 12))))
)
"#
    )
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch directory");
    dir
}

fn cypcb(args: &[&str], file: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(args)
        .arg(file)
        .env("RUST_LOG", "off")
        .output()
        .expect("cypcb runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// `source` written in `dir`, then saved as a `.cypcb` beside it.
fn saved(dir: &Path, source: &str) -> (PathBuf, PathBuf) {
    let kicad = dir.join("board.kicad_pcb");
    std::fs::write(&kicad, source).expect("the board is written");
    let design = dir.join("board.cypcb");
    let said = cypcb(
        &["from-kicad", "-o", design.to_str().expect("UTF-8")],
        &kicad,
    );
    assert!(design.exists(), "from-kicad wrote nothing\n{said}");
    (kicad, design)
}

/// The lines of the pour's `zone` block in a `.cypcb`.
fn zone_words(design: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(design).expect("the design is readable");
    text.lines()
        .skip_while(|line| !line.starts_with("zone "))
        .take_while(|line| *line != "}")
        .map(|line| line.trim().to_string())
        .collect()
}

/// The lines of the zone `to-kicad` writes for `design` that say how it is
/// filled, with the figures of a house for those the pour does not state.
fn written_fill(dir: &Path, design: &Path) -> Vec<String> {
    let out = dir.join("back.kicad_pcb");
    let said = cypcb(
        &[
            "to-kicad",
            "--preset",
            "jlcpcb",
            "-o",
            out.to_str().expect("UTF-8"),
        ],
        design,
    );
    let text = std::fs::read_to_string(&out).unwrap_or_else(|e| panic!("{e}\n{said}"));
    text.lines()
        .map(str::trim)
        .filter(|line| {
            ["(connect_pads", "(min_thickness", "(fill"]
                .iter()
                .any(|start| line.starts_with(start))
        })
        .map(str::to_string)
        .collect()
}

#[test]
fn a_saved_pour_states_what_its_zone_states() {
    for (pads, fill, words) in [
        ("", "", ["pads spokes", "islands removed"]),
        (
            " yes",
            " (island_removal_mode 1)",
            ["pads solid", "islands kept"],
        ),
        (
            " no",
            " (island_removal_mode 2)",
            ["pads none", "islands below 10"],
        ),
        (
            " thru_hole_only",
            " (island_removal_mode 2) (island_area_min 2.5)",
            ["pads spokes_on_drilled", "islands below 2.5"],
        ),
    ] {
        let dir = scratch("cypcb-pour-saved");
        let (_, design) = saved(&dir, &board(pads, fill));
        let found = zone_words(&design);
        for word in [
            "clearance 0.5mm",
            "min_width 0.22mm",
            "thermal 0.35mm spoke 0.3mm",
            words[0],
            words[1],
        ] {
            assert!(
                found.iter().any(|line| normalised(line) == word),
                "`{word}` not in {found:?} for {pads} {fill}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A line of the writer with the zeros it pads millimetres with taken off:
/// `clearance 0.500000mm` is `clearance 0.5mm`.
fn normalised(line: &str) -> String {
    line.split(' ')
        .map(|word| match word.strip_suffix("mm") {
            Some(number) if number.contains('.') => {
                format!("{}mm", number.trim_end_matches('0').trim_end_matches('.'))
            }
            _ => word.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn to_kicad_writes_back_what_the_zone_stated() {
    for (pads, fill) in [
        ("", ""),
        (" yes", " (island_removal_mode 1)"),
        (" no", ""),
        (
            " thru_hole_only",
            " (island_removal_mode 2) (island_area_min 2.5)",
        ),
    ] {
        let dir = scratch("cypcb-pour-back");
        let (_, design) = saved(&dir, &board(pads, fill));
        let back = written_fill(&dir, &design);
        assert_eq!(
            back,
            [
                format!("(connect_pads{pads} (clearance 0.5))"),
                "(min_thickness 0.22)".to_string(),
                format!("(fill yes (thermal_gap 0.35) (thermal_bridge_width 0.3){fill})"),
            ],
            "{pads} {fill}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `check` on the saved design finds the island where it finds it on the zone:
/// in a zone that keeps it, and not in one that takes it out.
#[test]
fn a_saved_pour_is_filled_as_its_zone_was() {
    for (fill, island) in [("", false), (" (island_removal_mode 1)", true)] {
        let dir = scratch("cypcb-pour-filled");
        let (kicad, design) = saved(&dir, &board("", fill));
        let on_zone = cypcb(&["check"], &kicad).contains("pour-island");
        let on_saved = cypcb(&["check"], &design).contains("pour-island");
        assert_eq!((on_zone, on_saved), (island, island), "{fill}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A word a pour leaves out is the figure of the house: a saved pour with only
/// its islands stated is written as a pour that states nothing, with its
/// islands kept.
#[test]
fn a_word_left_out_is_the_figure_of_the_house() {
    let dir = scratch("cypcb-pour-house");
    let (_, design) = saved(&dir, &board("", " (island_removal_mode 1)"));
    let text = std::fs::read_to_string(&design).expect("the design is readable");
    let keep = |line: &&str| {
        let word = line.trim();
        !["clearance", "min_width", "thermal", "pads"]
            .iter()
            .any(|start| word.starts_with(start))
    };
    let some: String = text
        .lines()
        .filter(keep)
        .map(|l| format!("{l}\n"))
        .collect();
    let none: String = some
        .lines()
        .filter(|line| !line.trim().starts_with("islands"))
        .map(|l| format!("{l}\n"))
        .collect();
    let some_file = dir.join("some.cypcb");
    let none_file = dir.join("none.cypcb");
    std::fs::write(&some_file, &some).expect("written");
    std::fs::write(&none_file, &none).expect("written");
    let with_islands = written_fill(&dir, &some_file);
    let house = written_fill(&dir, &none_file);
    // The same lines, the islands inside the fill the only difference.
    let mut expected = house.clone();
    let fill = expected.pop().expect("a fill line");
    let open = fill.strip_suffix(')').expect("the fill line closes");
    expected.push(format!("{open} (island_removal_mode 1))"));
    assert_eq!(with_islands, expected);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The copper a saved pour is made of is the copper of the zone: the Gerber of
/// its layer is the same file. The GND pad is round, so its spokes run at 45
/// degrees, as KiCad lays them.
#[test]
fn a_saved_pour_is_the_copper_of_its_zone() {
    for (pads, fill) in [
        ("", ""),
        (" yes", " (island_removal_mode 1)"),
        (" no", " (island_removal_mode 2) (island_area_min 2.5)"),
    ] {
        let dir = scratch("cypcb-pour-gerber");
        let source = board(pads, fill).replace(
            "(pad \"1\" smd rect (at 0 0) (size 1.2 1.2) (layers \"F.Cu\") (net 1 \"GND\"))",
            "(pad \"1\" smd circle (at 0 0) (size 1.2 1.2) (layers \"F.Cu\") (net 1 \"GND\"))",
        );
        assert!(source.contains("smd circle"));
        let (kicad, design) = saved(&dir, &source);
        let poured = |file: &Path, name: &str| {
            let out = dir.join(name);
            let said = cypcb(
                &[
                    "export",
                    "-o",
                    out.to_str().expect("UTF-8"),
                    "--house",
                    "jlcpcb",
                ],
                file,
            );
            let made = out.join("gerber").join(format!("{name}-F_Cu.gbr"));
            std::fs::read_to_string(&made)
                .unwrap_or_else(|e| panic!("{}: {e}\n{said}", made.display()))
        };
        let zone = poured(&kicad, "board");
        let saved_pour = poured(&design, "board");
        let copper = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|line| line.ends_with("D01*") || line.ends_with("D02*"))
                .map(str::to_string)
                .collect()
        };
        assert!(
            !copper(&zone).is_empty(),
            "no copper drawn for {pads} {fill}"
        );
        assert_eq!(copper(&zone), copper(&saved_pour), "{pads} {fill}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
