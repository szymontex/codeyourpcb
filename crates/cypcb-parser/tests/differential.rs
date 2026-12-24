#![cfg(all(feature = "rust-parser", feature = "tree-sitter-parser"))]
//! The Rust reader is checked against the parser it will replace.
//!
//! `cargo test -p cypcb-parser --features rust-parser --test differential`
//!
//! Both readers fill the same `ast.rs` types, so the comparison is their JSON.
//! Spans are stripped before comparing: tree-sitter's node boundaries and a
//! hand-written reader's are not the same bytes - a rule that includes a
//! trailing keyword, say - and pinning them now would be pinning tree-sitter's
//! shape rather than the language's meaning. Spans are step 1b, and the LSP is
//! the thing that will demand them.
//!
//! The skip list is down to the two boards written to fail parsing, where the
//! open question is error parity rather than coverage: both readers reject
//! them, and whether they say the same thing about them is step 1b.

use std::path::{Path, PathBuf};

use cypcb_parser::{reader, tree_sitter_parse as parse};

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("the crate sits two levels below the repo root")
        .join("examples")
}

/// Boards the reader does not claim, and why.
const NOT_YET: &[(&str, &str)] = &[
    ("invalid.cypcb", "written to fail parsing"),
    ("unknown_keyword.cypcb", "written to fail parsing"),
];

fn covered_examples() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = cypcb_fixtures::tree::tracked_in(examples_dir())
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "cypcb"))
        .filter(|path| {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            !NOT_YET.iter().any(|(skipped, _)| *skipped == name)
        })
        .collect();
    files.sort();
    files
}

/// The AST as JSON, with every `span` removed.
fn shape(ast: &cypcb_parser::SourceFile) -> serde_json::Value {
    let mut json = serde_json::to_value(ast).expect("the AST serializes");
    strip_spans(&mut json);
    json
}

fn strip_spans(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove("span");
            for (_, child) in map.iter_mut() {
                strip_spans(child);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                strip_spans(item);
            }
        }
        _ => {}
    }
}

#[test]
fn the_two_readers_agree_on_every_board_the_new_one_claims() {
    let files = covered_examples();
    assert!(
        files.len() >= 8,
        "the reader should cover most of the examples, got {}",
        files.len()
    );

    let mut differences = Vec::new();
    let mut definitions_compared = 0usize;
    for file in files {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let source = std::fs::read_to_string(&file).expect("the example is readable");

        let expected = parse(&source);
        let actual = reader::read(&source);

        if !actual.errors.is_empty() {
            differences.push(format!("{name}: the reader reported {:?}", actual.errors));
            continue;
        }
        if !expected.errors.is_empty() {
            differences.push(format!(
                "{name}: tree-sitter reported {:?}",
                expected.errors
            ));
            continue;
        }
        definitions_compared += expected.value.definitions.len();
        let (expected, actual) = (shape(&expected.value), shape(&actual.value));
        if expected != actual {
            differences.push(format!(
                "{name}:\n  tree-sitter: {}\n  reader:      {}",
                serde_json::to_string(&expected).unwrap_or_default(),
                serde_json::to_string(&actual).unwrap_or_default(),
            ));
        }
    }

    assert!(
        differences.is_empty(),
        "the readers disagree:\n{}",
        differences.join("\n")
    );

    // Two readers that both return nothing agree perfectly. This is the guard
    // against that: the boards compared above carry real definitions.
    eprintln!("compared {definitions_compared} definitions across the covered boards");
    assert!(
        definitions_compared >= 40,
        "only {definitions_compared} definitions were compared - the test is not exercising much"
    );
}

#[test]
fn the_list_of_boards_it_does_not_claim_is_real() {
    // A skip list that names a file which no longer exists is a skip nobody
    // notices. Each entry has to be a board that is actually there.
    for (name, reason) in NOT_YET {
        assert!(
            examples_dir().join(name).exists(),
            "{name} is skipped for {reason} and does not exist"
        );
    }
}

#[test]
fn a_board_the_reader_covers_still_reports_what_it_cannot_read() {
    // The reader collects errors rather than stopping, so a bad line has to
    // show up rather than being skipped into silence.
    let result = reader::read("board {\n    layers 2\n}\n");
    assert!(
        !result.errors.is_empty(),
        "a board with no name is an error, got none"
    );
}

#[test]
fn both_readers_place_a_courtyard_where_the_file_says() {
    // No example states a courtyard's centre, so the corpus above cannot tell
    // a reader that ignores `at` from one that reads it. A KiCad footprint's
    // origin is often pin 1, and this is the form a saved KiCad board uses.
    let source =
        "footprint HEADER {\n    pad 1 rect at 0mm, 0mm size 1.7mm x 1.7mm drill 1mm\n    \
                  courtyard 2.2mm x 4.74mm at 0mm, -1.27mm\n}\n\
                  footprint PLAIN {\n    courtyard 2mm x 1mm\n}\n";
    let (expected, actual) = (parse(source), reader::read(source));
    assert!(expected.errors.is_empty(), "{:?}", expected.errors);
    assert!(actual.errors.is_empty(), "{:?}", actual.errors);
    assert_eq!(shape(&expected.value), shape(&actual.value));

    let centres: Vec<Option<(f64, f64)>> = actual
        .value
        .definitions
        .iter()
        .filter_map(|definition| match definition {
            cypcb_parser::Definition::Footprint(fp) => Some(
                fp.courtyard_centre
                    .as_ref()
                    .map(|(x, y)| (x.value, y.value)),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(centres, vec![Some((0.0, -1.27)), None]);
}

#[test]
fn both_readers_keep_a_footprint_named_with_its_library_whole() {
    // A design names an index footprint `kicad::<library>:<name>`. The name is
    // a quoted string to both readers, so the `::` and the `:` in it are text
    // and not syntax, and the name reaches the index whole.
    let source = "component U1 ic \"kicad::Package_TO_SOT_SMD:SOT-23-5\" {\n    \
                  at 5mm, 5mm\n}\n";
    let (expected, actual) = (parse(source), reader::read(source));
    assert!(expected.errors.is_empty(), "{:?}", expected.errors);
    assert!(actual.errors.is_empty(), "{:?}", actual.errors);
    assert_eq!(shape(&expected.value), shape(&actual.value));

    let names: Vec<&str> = actual
        .value
        .definitions
        .iter()
        .filter_map(|definition| match definition {
            cypcb_parser::Definition::Component(component) => {
                Some(component.footprint.value.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(names, ["kicad::Package_TO_SOT_SMD:SOT-23-5"]);
}

#[test]
fn both_readers_read_the_copper_drawn_on_a_pad() {
    // No example carries a custom pad, so the corpus cannot tell a reader that
    // drops the block from one that reads it. `from-kicad` writes one for every
    // KiCad custom pad: a solder jumper's half moon, a land its maker drew.
    let source = "footprint JP {\n    \
                  pad 1 rect at 0mm, 0mm size 0.3mm x 0.3mm {\n        \
                  fill 0mm, -0.2mm to 3mm, -0.2mm to 3mm, 0.2mm to 0mm, 0.2mm\n        \
                  line 0mm, 0mm to 0mm, 1mm to 1mm, 1mm width 0.2mm\n        \
                  dot -0.5mm, 0mm radius 0.25mm\n    }\n    \
                  pad 2 rect at 2mm, 0mm size 0.3mm x 0.3mm\n}\n";
    let (expected, actual) = (parse(source), reader::read(source));
    assert!(expected.errors.is_empty(), "{:?}", expected.errors);
    assert!(actual.errors.is_empty(), "{:?}", actual.errors);
    assert_eq!(shape(&expected.value), shape(&actual.value));

    let pads: Vec<Vec<String>> = actual
        .value
        .definitions
        .iter()
        .filter_map(|definition| match definition {
            cypcb_parser::Definition::Footprint(fp) => Some(&fp.pads),
            _ => None,
        })
        .flatten()
        .map(|pad| {
            pad.drawn
                .iter()
                .map(|piece| match piece {
                    cypcb_parser::ast::DrawnDef::Fill { points, .. } => {
                        format!("fill {}", points.len())
                    }
                    cypcb_parser::ast::DrawnDef::Line { points, width, .. } => {
                        format!("line {} {}", points.len(), width.value)
                    }
                    cypcb_parser::ast::DrawnDef::Dot { centre, radius, .. } => {
                        format!("dot {} {} {}", centre.0.value, centre.1.value, radius.value)
                    }
                })
                .collect()
        })
        .collect();
    assert_eq!(
        pads,
        vec![
            vec![
                "fill 4".to_string(),
                "line 3 0.2".to_string(),
                "dot -0.5 0 0.25".to_string()
            ],
            vec![],
        ]
    );
}

#[test]
fn both_readers_refuse_a_drawn_fill_of_two_corners() {
    let source = "footprint JP {\n    \
                  pad 1 rect at 0mm, 0mm size 0.3mm x 0.3mm {\n        \
                  fill 0mm, 0mm to 1mm, 0mm\n    }\n}\n";
    let (expected, actual) = (parse(source), reader::read(source));
    assert!(!expected.errors.is_empty(), "the grammar took two corners");
    assert!(!actual.errors.is_empty(), "the reader took two corners");
}

/// The `on` list of every pad in a source, as each reader read it.
fn pad_layers(file: &cypcb_parser::ast::SourceFile) -> Vec<Option<cypcb_parser::ast::PadLayers>> {
    file.definitions
        .iter()
        .filter_map(|definition| match definition {
            cypcb_parser::Definition::Footprint(fp) => Some(&fp.pads),
            _ => None,
        })
        .flatten()
        .map(|pad| pad.on)
        .collect()
}

#[test]
fn both_readers_read_what_a_pad_is_on() {
    // `from-kicad` writes one for every KiCad pad that is not on what its
    // kind is: a test point without paste, a stencil window, an unplated hole.
    let source = "footprint TP {\n    \
                  pad 1 rect at 0mm, 0mm size 1mm x 1mm on copper, mask\n    \
                  pad 2 rect at 2mm, 0mm size 1mm x 1mm on paste\n    \
                  pad 3 circle at 4mm, 0mm size 2.7mm x 2.7mm drill 2.7mm on mask\n    \
                  pad 4 circle at 6mm, 0mm size 1.7mm x 1.7mm drill 1mm mask 0.1mm on copper, mask, paste {\n        \
                  dot 0mm, 0mm radius 1mm\n    }\n    \
                  pad 5 rect at 8mm, 0mm size 1mm x 1mm\n}\n";
    let (expected, actual) = (parse(source), reader::read(source));
    assert!(expected.errors.is_empty(), "{:?}", expected.errors);
    assert!(actual.errors.is_empty(), "{:?}", actual.errors);
    assert_eq!(shape(&expected.value), shape(&actual.value));
    let on = |copper, mask, paste| {
        Some(cypcb_parser::ast::PadLayers {
            copper,
            mask,
            paste,
        })
    };
    let read = vec![
        on(true, true, false),
        on(false, false, true),
        on(false, true, false),
        on(true, true, true),
        None,
    ];
    assert_eq!(pad_layers(&actual.value), read);
    assert_eq!(pad_layers(&expected.value), read);
}

#[test]
fn both_readers_refuse_a_layer_named_twice() {
    let source = "footprint TP {\n    pad 1 rect at 0mm, 0mm size 1mm x 1mm on copper, copper\n}\n";
    assert!(!parse(source).errors.is_empty(), "tree-sitter took it");
    assert!(
        !reader::read(source).errors.is_empty(),
        "the hand reader took it"
    );
}

#[test]
fn both_readers_read_the_boards_mask_margin() {
    // `from-kicad` writes it from a KiCad board's `pad_to_mask_clearance`.
    for (source, margin) in [
        (
            "board b {\n    size 10mm x 10mm\n    mask 0.1mm\n}\n",
            Some(100_000),
        ),
        (
            "board b {\n    size 10mm x 10mm\n    mask 0mm\n}\n",
            Some(0),
        ),
        ("board b {\n    size 10mm x 10mm\n}\n", None),
    ] {
        let (expected, actual) = (parse(source), reader::read(source));
        assert!(expected.errors.is_empty(), "{:?}", expected.errors);
        assert!(actual.errors.is_empty(), "{:?}", actual.errors);
        let mask = |file: &cypcb_parser::ast::SourceFile| -> Vec<Option<i64>> {
            file.definitions
                .iter()
                .filter_map(|definition| match definition {
                    cypcb_parser::Definition::Board(board) => {
                        Some(board.mask.as_ref().map(|margin| margin.to_nm().0))
                    }
                    _ => None,
                })
                .collect()
        };
        assert_eq!(mask(&actual.value), vec![margin], "{source}");
        assert_eq!(mask(&expected.value), vec![margin], "{source}");
    }
}

#[test]
fn both_readers_read_paste_on_a_board_and_on_a_pad() {
    // `from-kicad` writes them from a KiCad board's `pad_to_paste_clearance`
    // and a pad's `solder_paste_margin`.
    type Paste = (Option<i64>, Option<f64>);
    for (source, board, pad) in [
        (
            "board b {\n    size 10mm x 10mm\n    paste -0.05mm -10%\n}\n\nfootprint F {\n    pad 1 rect at 0mm, 0mm size 1mm x 2mm paste -20%\n}\n",
            (Some(-50_000), Some(-10.0)),
            (None, Some(-20.0)),
        ),
        (
            "board b {\n    size 10mm x 10mm\n    paste -2.5%\n}\n\nfootprint F {\n    pad 1 rect at 0mm, 0mm size 1mm x 2mm paste 0.1mm\n}\n",
            (None, Some(-2.5)),
            (Some(100_000), None),
        ),
        (
            "board b {\n    size 10mm x 10mm\n}\n\nfootprint F {\n    pad 1 rect at 0mm, 0mm size 1mm x 2mm\n}\n",
            (None, None),
            (None, None),
        ),
    ] {
        let (expected, actual) = (parse(source), reader::read(source));
        assert!(expected.errors.is_empty(), "{:?}", expected.errors);
        assert!(actual.errors.is_empty(), "{:?}", actual.errors);
        let figures = |spec: &cypcb_parser::ast::PasteSpec| -> Paste {
            (spec.margin.as_ref().map(|m| m.to_nm().0), spec.percent)
        };
        let paste = |file: &cypcb_parser::ast::SourceFile| -> Vec<Paste> {
            file.definitions
                .iter()
                .flat_map(|definition| match definition {
                    cypcb_parser::Definition::Board(board) => vec![figures(&board.paste)],
                    cypcb_parser::Definition::Footprint(footprint) => {
                        footprint.pads.iter().map(|pad| figures(&pad.paste)).collect()
                    }
                    _ => Vec::new(),
                })
                .collect()
        };
        assert_eq!(paste(&actual.value), vec![board, pad], "{source}");
        assert_eq!(paste(&expected.value), vec![board, pad], "{source}");
    }
}

#[test]
fn both_readers_read_words_in_copper() {
    // `from-kicad` writes one for every KiCad text on a copper layer.
    let source =
        "text \"TOP\" {\n    at 10mm, 22mm\n    layer top\n    height 2mm\n    copper 0.3mm\n}\n\n\
                  text \"IN\" {\n    at 20mm, 15mm\n    layer inner1\n    copper 0.2mm\n}\n\n\
                  text \"REV A\" {\n    at 5mm, 5mm\n}\n";
    let (expected, actual) = (parse(source), reader::read(source));
    assert!(expected.errors.is_empty(), "{:?}", expected.errors);
    assert!(actual.errors.is_empty(), "{:?}", actual.errors);
    assert_eq!(shape(&expected.value), shape(&actual.value));
    let words = |file: &cypcb_parser::ast::SourceFile| -> Vec<(Option<String>, Option<i64>)> {
        file.definitions
            .iter()
            .filter_map(|definition| match definition {
                cypcb_parser::Definition::Text(text) => Some((
                    text.layer.clone(),
                    text.copper.as_ref().map(|width| width.to_nm().0),
                )),
                _ => None,
            })
            .collect()
    };
    let read = vec![
        (Some("top".to_string()), Some(300_000)),
        (Some("inner1".to_string()), Some(200_000)),
        (None, None),
    ];
    assert_eq!(words(&actual.value), read);
    assert_eq!(words(&expected.value), read);
}
