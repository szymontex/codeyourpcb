//! `accept "<kind>" on <what it is about> because "<reason>"`, through the
//! command that reports it.
//!
//! `cargo test -p cypcb-cli --test a_finding_the_design_accepts`
//!
//! What has to hold is less that a finding can be put aside than that nothing
//! else goes with it: each case below is one way a statement could hide more
//! than it says.

use std::process::{Command, Output};

use serde_json::Value;

/// Two headers side by side under one shroud, and a third one clear of both.
const BOARD: &str = r#"version 1
board b {
    size 40mm x 20mm
    layers 2
    fab jlcpcb
}
component J1 connector "PIN-HDR-1x2" { value "A" at 10mm, 10mm }
component J2 connector "PIN-HDR-1x2" { value "B" at 14.5mm, 10mm }
component J3 connector "PIN-HDR-1x2" { value "C" at THIRD, 10mm }
net SIG { J1.2 J2.1 }
trace SIG { from J1.2 to J2.1 layer bottom width 0.25mm }
net NC { J1.1 J2.2 J3.1 }
"#;

const APART: &str = "30mm";
const AGAINST_J2: &str = "19mm";

fn run(tag: &str, third: &str, statements: &str, args: &[&str]) -> Output {
    let dir = cypcb_fixtures::scratch_dir(&format!("cypcb-accept-{tag}"));
    let file = dir.join("b.cypcb");
    let design = format!("{}{statements}\n", BOARD.replace("THIRD", third));
    std::fs::write(&file, design).expect("writable");
    Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .current_dir(&*dir)
        .args(args)
        .arg("b.cypcb")
        .output()
        .expect("the binary runs")
}

fn check(tag: &str, third: &str, statements: &str) -> Value {
    let output = run(tag, third, statements, &["check", "-o", "json"]);
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stderr)))
}

fn count(report: &Value, kind: &str) -> u64 {
    report["summary"][kind].as_u64().unwrap_or(0)
}

fn why(report: &Value) -> Vec<String> {
    let rows = report["unmatched"].as_array().expect("a list");
    rows.iter()
        .map(|row| row["why"].as_str().expect("a reason").to_string())
        .collect()
}

const ONE_SHROUD: &str = r#"accept "courtyard-clearance" on J2, J1 because "one shroud""#;

#[test]
fn it_leaves_the_violations_and_keeps_its_reason() {
    let before = check("before", APART, "");
    assert_eq!(count(&before, "courtyard-clearance"), 1, "{before}");
    assert_eq!(before["accepted"], serde_json::json!([]));

    let after = check("after", APART, ONE_SHROUD);
    assert_eq!(count(&after, "courtyard-clearance"), 0, "{after}");
    let accepted = after["accepted"].as_array().expect("a list");
    assert_eq!(accepted.len(), 1, "{after}");
    assert_eq!(accepted[0]["kind"], "courtyard-clearance");
    assert_eq!(accepted[0]["reason"], "one shroud");
    assert_eq!(accepted[0]["line"], 13, "the line of the statement");
    assert_eq!(why(&after), Vec::<String>::new());

    let left = |report: &Value| report["violations"].as_array().map(Vec::len);
    assert_eq!(
        left(&after).map(|rows| rows + 1),
        left(&before),
        "and nothing else left with it"
    );
}

#[test]
fn a_third_part_against_an_accepted_one_is_news() {
    let report = check("third", AGAINST_J2, ONE_SHROUD);
    assert_eq!(count(&report, "courtyard-clearance"), 1, "{report}");
    let row = report["violations"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["kind"] == "courtyard-clearance")
        .expect("the new one");
    let message = row["message"].as_str().expect("a message");
    assert!(message.contains("J3"), "{message}");

    // And naming one of two parts is not naming the finding.
    let half = r#"accept "courtyard-clearance" on J1 because "near the edge""#;
    let report = check("half", APART, half);
    assert_eq!(count(&report, "courtyard-clearance"), 1, "{report}");
    assert!(why(&report)[0].contains("every part"), "{report}");
}

#[test]
fn another_kind_of_finding_between_the_same_two_is_news() {
    let gap = r#"accept "clearance" on J1, J2 because "one shroud""#;
    let report = check("other-kind", APART, gap);
    assert_eq!(count(&report, "courtyard-clearance"), 1, "{report}");
    assert_eq!(report["accepted"], serde_json::json!([]), "{report}");
    assert_eq!(why(&report).len(), 1, "{report}");
}

#[test]
fn a_pin_is_accepted_and_its_neighbours_are_not() {
    let open = check("open", APART, "");
    let pins = count(&open, "unrouted-pin");
    assert!(pins > 1, "{open}");

    let one = r#"accept "unrouted-pin" on J3.1 because "wired by hand""#;
    let report = check("pin", APART, one);
    assert_eq!(count(&report, "unrouted-pin"), pins - 1, "{report}");

    let part = r#"accept "unrouted-pin" on J3 because "wired by hand""#;
    let report = check("part", APART, part);
    assert_eq!(
        count(&report, "unrouted-pin"),
        pins,
        "the part is not a pin"
    );
}

#[test]
fn copper_touching_copper_is_not_accepted() {
    let short = "trace NC { path 10mm, 10mm -> 13.23mm, 10mm layer bottom width 0.25mm }";
    let before = check("short", APART, short);
    let touching = count(&before, "clearance");
    assert!(touching > 0, "{before}");

    let statements = format!(
        "{short}\n{}\n{}",
        r#"accept "clearance" on net NC, J2 because "it is fine""#,
        r#"accept "clearance" on net NC, net SIG because "it is fine""#
    );
    let after = check("short-accepted", APART, &statements);
    assert_eq!(count(&after, "clearance"), touching, "{after}");
    assert_eq!(why(&after).len(), 2, "{after}");
    for said in why(&after) {
        assert!(said.contains("copper touching copper"), "{said}");
    }
}

#[test]
fn a_statement_that_matches_nothing_says_what_to_change() {
    for (tag, statement, hint) in [
        (
            "kind",
            r#"accept "curtyard" on J1 because "x""#,
            "courtyard-clearance",
        ),
        (
            "part-gone",
            r#"accept "clearance" on J9 because "x""#,
            "no part `J9`",
        ),
        (
            "net-gone",
            r#"accept "clearance" on net XX because "x""#,
            "no net `XX`",
        ),
        (
            "fixed",
            r#"accept "drill-size" on J1 because "x""#,
            "finds nothing",
        ),
    ] {
        let report = check(tag, APART, statement);
        let said = why(&report);
        assert_eq!(said.len(), 1, "{report}");
        assert!(said[0].contains(hint), "{statement}: {}", said[0]);
        assert_eq!(report["unmatched"][0]["line"], 13);
    }
}

#[test]
fn the_report_a_person_reads_names_it_and_the_board_passes() {
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/accepted-findings.cypcb"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["check", root])
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("Accepted by the design:"), "{said}");
    assert!(
        said.contains("because one shroud covers both headers"),
        "{said}"
    );
    assert!(!said.contains("accepts nothing"), "{said}");

    let out = cypcb_fixtures::scratch_dir("cypcb-accept-export");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["export", root, "-o"])
        .arg(&*out)
        .output()
        .expect("the binary runs");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("accepts 3 finding(s)"), "{said}");
    assert!(!said.contains("DRC violation(s)"), "{said}");
}

#[test]
fn what_does_not_travel_to_or_from_kicad_is_said() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-accept-kicad");
    let design = dir.join("b.cypcb");
    let text = format!("{}{ONE_SHROUD}\n", BOARD.replace("THIRD", APART));
    std::fs::write(&design, text).expect("writable");
    let cypcb = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
            .current_dir(&*dir)
            .args(args)
            .output()
            .expect("the binary runs");
        String::from_utf8_lossy(&output.stderr).to_string()
    };
    let out = cypcb(&["to-kicad", "b.cypcb"]);
    assert!(out.contains("1 finding(s) this design accepts"), "{out}");

    // Both shapes KiCad has written: a string, and a pair with a comment.
    let project = r#"{"board": {"design_settings": {"drc_exclusions": [
        "via_dangling|139050000|55475000|63bbfb0d|00000000",
        ["courtyards_overlap|100221000|45955000|11659109|86b7aa3e", "Intentional Overlap"]
    ]}}}"#;
    std::fs::write(dir.join("b.kicad_pro"), project).expect("writable");
    let back = cypcb(&["from-kicad", "b.kicad_pcb", "-o", "back.cypcb"]);
    assert!(
        back.contains("excludes 2 finding(s)")
            && back.contains("courtyards_overlap: \"Intentional Overlap\", via_dangling"),
        "{back}"
    );
    let design = std::fs::read_to_string(dir.join("back.cypcb")).expect("the design is written");
    assert!(design.contains("component J1"), "{design}");
    assert!(!design.contains("accept"), "{design}");
}

#[test]
fn a_board_that_is_routed_keeps_its_statements() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-accept-route");
    let file = dir.join("b.cypcb");
    let design = format!("{}{ONE_SHROUD}\n", BOARD.replace("THIRD", APART));
    std::fs::write(&file, design).expect("writable");
    let routed = dir.join("r.cypcb");
    let output = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["route", "--fast", "-o"])
        .arg(&routed)
        .arg(&file)
        .output()
        .expect("the binary runs");
    assert!(output.status.success());
    let written = std::fs::read_to_string(&routed).expect("the routed board");
    assert!(written.contains(ONE_SHROUD), "{written}");
}
