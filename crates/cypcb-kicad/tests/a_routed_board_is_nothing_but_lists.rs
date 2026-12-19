//! KiCad opens the board `cypcb route` writes.
//!
//! `cargo test -p cypcb-kicad --test a_routed_board_is_nothing_but_lists`
//!
//! Until 2026-12-19 the writer put `; routed by cypcb` ahead of its copper.
//! `kicad-cli pcb drc` 10.0.6 on such a board: `Failed to load board: Expecting
//! '('`. Our own reader passes over a loose word, so nothing here noticed. The
//! rule KiCad reads by is asked for in its own right: inside `(kicad_pcb` stand
//! lists and nothing else.

use std::collections::HashMap;

use cypcb_core::{Nm, Point};
use cypcb_kicad::writer::append_routing_declaring;
use cypcb_router::types::{RouteSegment, RoutingResult, ViaPlacement};
use cypcb_world::components::Layer;
use cypcb_world::NetId;

/// The words that stand inside the board's own list and in none of its parts.
fn loose_words(board: &str) -> Vec<String> {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    let mut loose = String::new();
    for c in board.chars() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = c == '\\' && !escaped;
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        loose.push(if depth == 1 && !"()".contains(c) {
            c
        } else {
            ' '
        });
    }
    assert_eq!(depth, 0, "every list is closed");
    let words: Vec<String> = loose.split_whitespace().map(str::to_string).collect();
    assert_eq!(words.first().map(String::as_str), Some("kicad_pcb"));
    words[1..].to_vec()
}

fn routed(source: &str, declare: &[(i64, String)]) -> String {
    let net = NetId::new(0);
    let at = |x: f64| Point::from_mm(x, 2.0);
    let width = Nm::from_mm(0.2);
    let routing = RoutingResult::complete(
        vec![RouteSegment::new(
            net,
            Layer::TopCopper,
            width,
            at(1.0),
            at(5.0),
        )],
        vec![ViaPlacement::through_hole(net, at(5.0), Nm::from_mm(0.3))],
    );
    let numbers = HashMap::from([(net, 1)]);
    append_routing_declaring(source, &routing, &numbers, (100.0, 100.0), declare)
        .expect("the board is written")
}

const BOARD: &str = "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  \
                     (title_block (comment 1 \"a \\\") ; b\"))\n  \
                     (net 0 \"\")\n  (net 1 \"A\")\n  (footprint \"R\")\n)\n";

#[test]
fn the_copper_goes_in_as_lists() {
    assert_eq!(loose_words(BOARD), [""; 0]);
    for declare in [vec![], vec![(1, "A".to_string())]] {
        let written = routed(BOARD, &declare);
        assert!(written.contains("(segment ") && written.contains("(via "));
        assert_eq!(loose_words(&written), [""; 0], "{written}");
    }
}

#[test]
fn a_board_an_older_build_routed_is_mended() {
    let old = include_str!("../../cypcb-cli/tests/fixtures/qfp_fanout_laid_too_near.kicad_pcb");
    assert_eq!(loose_words(old), [";", "routed", "by", "cypcb"]);
    let written = routed(old, &[]);
    assert_eq!(loose_words(&written), [""; 0]);
    let tracks = |board: &str| board.matches("(segment ").count();
    assert_eq!(tracks(&written), tracks(old) + 1, "its copper stays");
}
