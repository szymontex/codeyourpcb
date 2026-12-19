//! An `accept` statement, out through the writer and back.
//!
//! `cargo test -p cypcb-world --test an_accepted_finding_survives_being_written_down`
//!
//! Dropped on a save, every finding the designer had put aside would be news
//! on the next check, and the reasons would be gone.

use cypcb_world::dsl::{accept_as_written, board_as_dsl};
use cypcb_world::footprint::FootprintLibrary;
use cypcb_world::{sync_ast_to_world, BoardWorld};

const STATEMENTS: [&str; 3] = [
    r#"accept "courtyard-clearance" on J1, J2 because "one shroud covers both""#,
    r#"accept "unconnected-pin" on J1.1 because "spare""#,
    r#"accept "trace-width" on net "D+", net SIG because "stubs""#,
];

fn read(source: &str) -> BoardWorld {
    let parsed = cypcb_parser::parse(source);
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    let mut world = BoardWorld::new();
    let mut library = FootprintLibrary::new();
    let synced = sync_ast_to_world(&parsed.value, source, &mut world, &mut library);
    assert!(synced.errors.is_empty(), "{:?}", synced.errors);
    world
}

#[test]
fn every_kind_of_subject_comes_back_word_for_word() {
    let source = format!(
        "version 1\nboard b {{\n    size 30mm x 20mm\n    layers 2\n}}\n\
         component J1 connector \"PIN-HDR-1x2\" {{ value \"A\" at 5mm, 5mm }}\n{}\n",
        STATEMENTS.join("\n")
    );
    let mut world = read(&source);
    let written = board_as_dsl(&mut world);
    for statement in STATEMENTS {
        assert!(written.contains(statement), "{statement}\n{written}");
    }
    let again: Vec<String> = read(&written)
        .accepted()
        .iter()
        .map(accept_as_written)
        .collect();
    assert_eq!(again, STATEMENTS);
}
