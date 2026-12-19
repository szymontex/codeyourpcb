//! One contact, one row - and the counts do not move.
//!
//! `cargo test -p cypcb-cli --test one_contact_gets_one_row`
//!
//! `ClearanceRule` compares pairs of *segments* and a trace is a polyline, so
//! two traces running beside each other for 10mm are one fault and as many
//! rows as they have segments in that stretch. Measured on the shipped boards:
//! 759 rows for 484 contacts, and 24 rows for one `U1 <-> trace 'GND'` on
//! `qfp_fanout`. A designer reading that report sees one problem two dozen
//! times.
//!
//! What this test pins is the half of the fix that is safe to make: the
//! **listing** groups, and every **count** stays a count of rows. The header,
//! the per-kind summary and the shorts line feed nothing, but the same numbers
//! appear in `benchmark_validation`'s ratchets, in
//! `cypcb_autoroute::noise_band` and in every table in `docs/routing.md` - a
//! display change that quietly moved them would be a re-baseline pretending to
//! be a tidy-up.
//!
//! Since 2026-09-26 the rule counts one row per place - one unbroken run of a
//! trace too close to one pad, one via or one other net's trace - so a run
//! along one pad is one row however many segments it takes. On the shipped
//! benchmarks 319 rows for 152 contacts became 219 for the same 152. That was a
//! re-baseline and says so, in the ratchets and the bands; this test still
//! holds the listing to grouping and the counts to rows.

use std::path::{Path, PathBuf};
use std::process::Command;

fn cypcb_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_cypcb"))
}

/// What `cypcb check` says about a board of `tests/fixtures` by that name.
///
/// `qfp_fanout_laid_too_near` is the fine-pitch benchmark as the router laid it
/// before 2026-12-19: 40 clearance rows over 34 contacts. A board has to be
/// able to show the thing this test checks, and what `route` writes now holds
/// no clearance fault to group.
fn check_a_board(name: &str) -> String {
    let board = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let checked = Command::new(cypcb_binary())
        .arg("check")
        .arg(&board)
        .output()
        .expect("the CLI runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr)
    )
}

/// What the summary says a kind's row count is.
fn summary_count(report: &str, kind: &str) -> usize {
    report
        .lines()
        .find_map(|line| line.trim().strip_prefix(&format!("{kind}: ")))
        .and_then(|rest| rest.trim().parse().ok())
        .unwrap_or_else(|| panic!("no summary line for {kind} in:\n{report}"))
}

#[test]
fn the_listing_groups_and_the_summary_does_not() {
    let report = check_a_board("qfp_fanout_laid_too_near.kicad_pcb");

    let rows = summary_count(&report, "clearance");
    let printed = report
        .lines()
        .filter(|line| line.contains("clearance at ("))
        .count();
    let notes = report
        .lines()
        .filter(|line| line.contains("more place(s)"))
        .count();

    assert!(
        rows > 0,
        "the routed board should have clearance faults:\n{report}"
    );
    assert!(
        printed < rows,
        "the listing has to be shorter than the row count, or nothing was \
         grouped: {printed} rows printed against {rows} counted\n{report}"
    );
    assert!(
        notes > 0,
        "a grouped row has to say it stands for more than itself\n{report}"
    );
}

#[test]
fn every_grouped_row_says_how_many_it_stands_for() {
    let report = check_a_board("qfp_fanout_laid_too_near.kicad_pcb");

    let rows = summary_count(&report, "clearance");
    let printed = report
        .lines()
        .filter(|line| line.contains("clearance at ("))
        .count();
    let hidden: usize = report
        .lines()
        .filter_map(|line| line.trim().strip_prefix("and "))
        .filter_map(|rest| rest.split_whitespace().next())
        .filter_map(|count| count.parse::<usize>().ok())
        .sum();

    assert_eq!(
        printed + hidden,
        rows,
        "every row is either printed or counted in a note; {printed} printed \
         plus {hidden} noted is not {rows}\n{report}"
    );
}

#[test]
fn the_header_still_counts_rows() {
    // The number the ratchets and the bands are made of. If grouping ever
    // reaches it, every published figure in this project moves at once.
    let report = check_a_board("qfp_fanout_laid_too_near.kicad_pcb");
    let header: usize = report
        .lines()
        .find_map(|line| line.split(" DRC violation(s)").next()?.trim().parse().ok())
        .unwrap_or_else(|| panic!("no header count in:\n{report}"));

    // Only the per-kind lines. The block ends with a sentence about copper
    // touching copper, which also parses as `<something>: <number>` and would
    // be added twice - the first draft of this test did exactly that.
    let by_kind: usize = report
        .lines()
        .skip_while(|line| !line.starts_with("Summary:"))
        .filter_map(|line| line.split_once(": "))
        .filter(|(kind, _)| !kind.trim().contains(' '))
        .filter_map(|(_, count)| count.trim().parse::<usize>().ok())
        .sum();

    assert_eq!(
        header, by_kind,
        "the header and the per-kind summary are both row counts\n{report}"
    );
}

#[test]
fn the_summary_reconciles_the_two_numbers() {
    // The listing prints one clearance row per contact and the summary counts
    // rows, so on a routed board they disagree. A reader with no line
    // explaining that is left to work out which of the two is the board.
    let report = check_a_board("qfp_fanout_laid_too_near.kicad_pcb");

    let rows = summary_count(&report, "clearance");
    let printed = report
        .lines()
        .filter(|line| line.contains("clearance at ("))
        .count();

    let line = report
        .lines()
        .find(|line| line.contains("clearance rows describe"))
        .unwrap_or_else(|| panic!("no reconciling line in:\n{report}"));

    assert!(
        line.contains(&format!("{rows} clearance rows")),
        "the line has to quote the summary's own count of {rows}: {line}"
    );
    assert!(
        line.contains(&format!("describe {printed} contacts")),
        "and the number of rows it actually listed, {printed}: {line}"
    );
}

#[test]
fn a_board_with_nothing_to_group_says_nothing() {
    // Every contact reported once means the two numbers agree, and a sentence
    // reconciling them would be noise.
    let report = check_a_board(
        "../../../../tests/fixtures/kicad-tools/boards/03-usb-joystick/usb_joystick_routed.kicad_pcb",
    );
    assert_eq!(summary_count(&report, "clearance"), 1);
    assert!(
        !report.contains("clearance rows describe"),
        "nothing was grouped, so there is nothing to reconcile:\n{report}"
    );
}
