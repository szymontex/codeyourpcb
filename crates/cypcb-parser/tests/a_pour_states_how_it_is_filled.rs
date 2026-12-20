//! The words a pour states its fill by: `clearance`, `min_width`,
//! `thermal ... spoke ...`, `pads` and `islands`.

use cypcb_parser::ast::{Definition, IslandsDef, PadsJoin, PourFillDef, SourceFile};
use cypcb_parser::ParseResult;

const BOARD: &str = "board t {\n    size 40mm x 40mm\n    layers 2\n}\n";

fn zone(words: &str) -> String {
    format!("{BOARD}\nzone gnd {{\n    bounds 5mm, 5mm to 35mm, 35mm\n    layer top\n    net GND\n{words}}}\n")
}

fn fill_of(read: &ParseResult<SourceFile>) -> PourFillDef {
    read.value
        .definitions
        .iter()
        .find_map(|definition| match definition {
            Definition::Zone(zone) => Some(zone.fill.clone()),
            _ => None,
        })
        .expect("the zone is read")
}

const EVERY_WORD: &str = "    clearance 0.4mm\n    min_width 0.2mm\n    thermal 0.3mm spoke 0.25mm\n    pads spokes_on_drilled\n    islands below 2.5\n";

#[test]
fn every_word_is_read() {
    let read = cypcb_parser::parse(&zone(EVERY_WORD));
    assert!(read.errors.is_empty(), "{:?}", read.errors);
    let fill = fill_of(&read);
    let nm = |d: Option<&cypcb_parser::ast::Dimension>| d.map(|d| d.to_nm().0);
    assert_eq!(nm(fill.clearance.as_ref()), Some(400_000));
    assert_eq!(nm(fill.min_width.as_ref()), Some(200_000));
    let (gap, spoke) = fill.thermal.expect("the thermal clause");
    assert_eq!((gap.to_nm().0, spoke.to_nm().0), (300_000, 250_000));
    assert_eq!(fill.pads, Some(PadsJoin::SpokesOnDrilled));
    assert_eq!(fill.islands, Some(IslandsDef::Below(2.5)));
}

#[test]
fn each_join_and_each_island_word_is_read() {
    for (word, join) in [
        ("spokes", PadsJoin::Spokes),
        ("spokes_on_drilled", PadsJoin::SpokesOnDrilled),
        ("solid", PadsJoin::Solid),
        ("none", PadsJoin::None),
    ] {
        let read = cypcb_parser::parse(&zone(&format!("    pads {word}\n")));
        assert!(read.errors.is_empty(), "pads {word}: {:?}", read.errors);
        assert_eq!(fill_of(&read).pads, Some(join), "pads {word}");
    }
    for (word, islands) in [("kept", IslandsDef::Kept), ("removed", IslandsDef::Removed)] {
        let read = cypcb_parser::parse(&zone(&format!("    islands {word}\n")));
        assert!(read.errors.is_empty(), "islands {word}: {:?}", read.errors);
        assert_eq!(fill_of(&read).islands, Some(islands), "islands {word}");
    }
}

#[test]
fn a_pour_that_says_nothing_states_no_fill() {
    let read = cypcb_parser::parse(&zone(""));
    assert!(read.errors.is_empty(), "{:?}", read.errors);
    assert!(!fill_of(&read).is_stated());
    for words in [
        "    clearance 0.4mm\n",
        "    pads solid\n",
        "    islands kept\n",
    ] {
        assert!(
            fill_of(&cypcb_parser::parse(&zone(words))).is_stated(),
            "{words}"
        );
    }
}

const WRONG: &[&str] = &[
    "    clearance\n",
    "    min_width wide\n",
    "    thermal 0.3mm\n",
    "    thermal 0.3mm 0.25mm\n",
    "    pads wobbly\n",
    "    pads\n",
    "    islands\n",
    "    islands below\n",
    "    islands below -1\n",
];

#[test]
fn a_word_without_its_figure_is_an_error() {
    for words in WRONG {
        let read = cypcb_parser::parse(&zone(words));
        assert!(!read.errors.is_empty(), "no error for {words:?}");
    }
}

#[cfg(feature = "tree-sitter-parser")]
#[test]
fn both_readers_read_the_words_alike() {
    let json = |fill: PourFillDef| {
        let mut value = serde_json::to_value(fill).expect("serialises");
        strip_spans(&mut value);
        value
    };
    let ours = cypcb_parser::reader::read(&zone(EVERY_WORD));
    let theirs = cypcb_parser::tree_sitter_parse(&zone(EVERY_WORD));
    assert!(theirs.errors.is_empty(), "{:?}", theirs.errors);
    assert_eq!(json(fill_of(&ours)), json(fill_of(&theirs)));
    for words in WRONG {
        let theirs = cypcb_parser::tree_sitter_parse(&zone(words));
        assert!(!theirs.errors.is_empty(), "tree-sitter took {words:?}");
    }
}

#[cfg(feature = "tree-sitter-parser")]
fn strip_spans(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            map.remove("span");
            map.values_mut().for_each(strip_spans);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(strip_spans),
        _ => {}
    }
}
