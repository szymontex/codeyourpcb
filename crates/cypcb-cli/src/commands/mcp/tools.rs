//! What an agent can ask for, and the command that answers it.
//!
//! Every tool but `language` runs this same binary as a command of its own.
//! An agent and a person asking about one board therefore read one answer,
//! because it is one command that gave it; a board that crashes the checker
//! takes down one call and not the conversation; and cancelling a route stops
//! it, which a thread in this process could not promise.

use std::path::Path;
use std::process::{Child, Command, Stdio};

use serde_json::{json, Map, Value};

use super::language;

/// What a client may hand its model about this server as a whole.
pub const INSTRUCTIONS: &str = "\
CodeYourPCB designs printed circuit boards as text. A design is a `.cypcb` file \
you write and edit like source code; every tool takes the path of one. Read \
`language` before writing your first file. The usual loop: edit the file, `check` \
it, mend what it reports, `route` it, `check` the routed file, then `export`. \
Relative paths start from the directory this server was started in.";

/// How many violations `check` lists when nobody says.
const ROWS: u64 = 50;

/// The most text of a command's own that is passed on, in characters.
///
/// A KiCad board can come with a warning per pad, and the model's context is
/// not the place for ten thousand of them. The end is kept as well as the
/// beginning because that is where a command says why it stopped.
const TEXT: usize = 12_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Flag,
    Count,
}

/// One argument of a tool. The schema a client is shown and the check its
/// call goes through are both read from here, so they cannot disagree.
struct Argument {
    name: &'static str,
    kind: Kind,
    required: bool,
    about: &'static str,
}

const fn required(name: &'static str, about: &'static str) -> Argument {
    Argument {
        name,
        kind: Kind::Text,
        required: true,
        about,
    }
}

const fn optional(name: &'static str, kind: Kind, about: &'static str) -> Argument {
    Argument {
        name,
        kind,
        required: false,
        about,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Asks {
    Language,
    Describe,
    Check,
    Route,
    Score,
    Export,
    FromKicad,
}

pub struct Tool {
    asks: Asks,
    name: &'static str,
    title: &'static str,
    about: &'static str,
    /// Whether it writes files, over ones of the same name if they are there.
    writes: bool,
    arguments: &'static [Argument],
}

const BOARD: &str = "Path of the board: a `.cypcb` design or a `.kicad_pcb` file";
const PRESET: &str = "The fabricator whose rules apply, such as `jlcpcb` or `oshpark`. \
                      Without it the board's own `fab` line decides, and JLCPCB when it has none";

const TOOLS: &[Tool] = &[
    Tool {
        asks: Asks::Language,
        name: "language",
        title: "Read the language reference",
        about: "How to write a `.cypcb` design. Without `section`, the list of sections and \
                one whole board; with it, every section whose title contains those words.",
        writes: false,
        arguments: &[optional(
            "section",
            Kind::Text,
            "Part of a section's title, such as `net definition` or `pour`",
        )],
    },
    Tool {
        asks: Asks::Describe,
        name: "describe",
        title: "Describe a board",
        about: "What is on a board. For a `.cypcb` design: its size and layers, every \
                component with its place in millimetres, every net with the pins on it, and \
                how many traces, vias and zones there are. For a `.kicad_pcb` file: its size, \
                its counts, and what could not be read from it.",
        writes: false,
        arguments: &[required("file", BOARD)],
    },
    Tool {
        asks: Asks::Check,
        name: "check",
        title: "Check a board against design rules",
        about: "Read a board and check it against a fabricator's design rules. `ok` says \
                whether it passed, `summary` counts every violation by kind, and \
                `violations` lists them worst first with the place, what was measured, what \
                was required and the line of the file. `accepted` lists what the design \
                accepts with an `accept` statement, and why. A file that cannot be read comes back \
                as an error naming the line.",
        writes: false,
        arguments: &[
            required("file", BOARD),
            optional("preset", Kind::Text, PRESET),
            optional(
                "kind",
                Kind::Text,
                "List violations of this kind only, as `summary` spells it, such as `clearance`",
            ),
            optional(
                "limit",
                Kind::Count,
                "The most violations to list, 50 unless said. 0 asks for the summary alone",
            ),
        ],
    },
    Tool {
        asks: Asks::Route,
        name: "route",
        title: "Route a board",
        about: "Lay the traces and vias a board still needs, and write the routed board to a \
                new file; the answer names it and counts what the checker finds in it. Ranks \
                many cost models and keeps the best, which takes minutes on a large board: \
                `fast` routes once.",
        writes: true,
        arguments: &[
            required("file", BOARD),
            optional(
                "output",
                Kind::Text,
                "Where to write the routed board. Without it, `board.cypcb` becomes \
                 `board.routed.cypcb` beside it",
            ),
            optional(
                "fast",
                Kind::Flag,
                "Route once with the default settings. Quicker, usually more violations",
            ),
            optional("preset", Kind::Text, PRESET),
        ],
    },
    Tool {
        asks: Asks::Score,
        name: "score",
        title: "Measure a board's routing",
        about: "Trace length in nanometres, vias, violations, shorts, unrouted pins and split \
                nets as numbers. A board with no traces is routed once in memory first; nothing is \
                written.",
        writes: false,
        arguments: &[
            required("file", BOARD),
            optional("preset", Kind::Text, PRESET),
        ],
    },
    Tool {
        asks: Asks::Export,
        name: "export",
        title: "Write the manufacturing files",
        about: "Write Gerber, drill, bill of materials and placement files. Refuses a board \
                with copper touching copper, which cannot work; `force` writes it anyway and \
                is for a person to ask for.",
        writes: true,
        arguments: &[
            required("file", BOARD),
            optional(
                "output",
                Kind::Text,
                "The directory to write into, `output` unless said",
            ),
            optional(
                "house",
                Kind::Text,
                "Whose file names and formats to use: `jlcpcb` unless said, or `pcbway`",
            ),
            optional(
                "force",
                Kind::Flag,
                "Write the files although copper touches copper",
            ),
        ],
    },
    Tool {
        asks: Asks::FromKicad,
        name: "from_kicad",
        title: "Turn a KiCad board into a design",
        about: "Write a `.kicad_pcb` board out as a `.cypcb` design that can be read and \
                edited as text. What the language has no word for is named in the answer.",
        writes: true,
        arguments: &[
            required("file", "Path of the `.kicad_pcb` file"),
            optional(
                "output",
                Kind::Text,
                "Where to write the design. Without it, the same name ending in `.cypcb`",
            ),
        ],
    },
];

pub fn named(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

/// The tools as `tools/list` gives them.
pub fn listed() -> Vec<Value> {
    TOOLS.iter().map(Tool::listed).collect()
}

impl Tool {
    fn listed(&self) -> Value {
        let mut properties = Map::new();
        for argument in self.arguments {
            let mut schema = json!({ "description": argument.about });
            match argument.kind {
                Kind::Text => schema["type"] = json!("string"),
                Kind::Flag => schema["type"] = json!("boolean"),
                Kind::Count => {
                    schema["type"] = json!("integer");
                    schema["minimum"] = json!(0);
                }
            }
            properties.insert(argument.name.to_string(), schema);
        }
        let needed: Vec<&str> = self
            .arguments
            .iter()
            .filter(|argument| argument.required)
            .map(|argument| argument.name)
            .collect();
        let mut schema = json!({
            "type": "object",
            "properties": properties,
            "additionalProperties": false,
        });
        if !needed.is_empty() {
            schema["required"] = json!(needed);
        }
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.about,
            "inputSchema": schema,
            "annotations": {
                "readOnlyHint": !self.writes,
                "destructiveHint": self.writes,
                "idempotentHint": true,
                "openWorldHint": false,
            },
        })
    }

    /// The first thing wrong with a call, worded so the next one is right.
    fn refuse(&self, given: &Map<String, Value>) -> Result<(), String> {
        for (name, value) in given {
            let Some(argument) = self.arguments.iter().find(|known| known.name == name) else {
                let known: Vec<String> = self
                    .arguments
                    .iter()
                    .map(|argument| format!("`{}`", argument.name))
                    .collect();
                return Err(format!(
                    "`{}` has no argument `{name}`. It takes {}.",
                    self.name,
                    known.join(", ")
                ));
            };
            let (fits, wants) = match argument.kind {
                Kind::Text => (
                    value.as_str().is_some_and(|text| !text.trim().is_empty()),
                    "some text",
                ),
                Kind::Flag => (value.is_boolean(), "`true` or `false`"),
                Kind::Count => (value.is_u64(), "a whole number, 0 or more"),
            };
            if !fits {
                return Err(format!("`{name}` is {wants}, not `{value}`."));
            }
        }
        match self
            .arguments
            .iter()
            .find(|argument| argument.required && !given.contains_key(argument.name))
        {
            Some(missing) => Err(format!(
                "`{}` needs `{}`: {}.",
                self.name, missing.name, missing.about
            )),
            None => Ok(()),
        }
    }
}

/// What a call turns into.
pub enum Prepared {
    /// Answered from what is compiled in.
    Answer(Value),
    /// A command to run.
    Job(Job),
}

pub struct Job {
    arguments: Vec<String>,
    reads: Reads,
}

/// What is made of what the command printed.
enum Reads {
    /// The violations, as many as were asked for.
    Violations { kind: Option<String>, limit: usize },
    /// The model `parse` prints, gathered by net.
    Model,
    /// JSON, as it came.
    Json,
    /// Prose, as it came.
    Prose,
}

pub fn prepare(tool: &Tool, given: &Map<String, Value>) -> Result<Prepared, String> {
    tool.refuse(given)?;
    let text = |name: &str| given.get(name).and_then(Value::as_str);
    let flag = |name: &str| given.get(name).and_then(Value::as_bool) == Some(true);

    if tool.asks == Asks::Language {
        return match text("section") {
            None => Ok(Prepared::Answer(prose(&language::contents()))),
            Some(wanted) => language::section(wanted)
                .map(|found| Prepared::Answer(prose(&found)))
                .ok_or_else(|| {
                    format!(
                        "no section's title contains `{wanted}`.\n\n{}",
                        language::contents()
                    )
                }),
        };
    }

    let file = text("file").unwrap_or_default();
    let mut arguments: Vec<String> = Vec::new();
    let mut say = |words: &[&str]| arguments.extend(words.iter().map(|word| word.to_string()));
    let reads = match tool.asks {
        Asks::Language => unreachable!("answered above"),
        Asks::Describe if crate::board_source::is_kicad(Path::new(file)) => {
            say(&["parse-kicad"]);
            Reads::Json
        }
        Asks::Describe => {
            say(&["parse", "--output", "json"]);
            Reads::Model
        }
        Asks::Check => {
            say(&["check", "--output", "json"]);
            let limit = given.get("limit").and_then(Value::as_u64).unwrap_or(ROWS);
            Reads::Violations {
                kind: text("kind").map(str::to_string),
                limit: usize::try_from(limit).unwrap_or(usize::MAX),
            }
        }
        Asks::Route => {
            say(&["route", "--in-house"]);
            if flag("fast") {
                say(&["--fast"]);
            }
            Reads::Prose
        }
        Asks::Score => {
            say(&["score"]);
            Reads::Json
        }
        Asks::Export => {
            say(&["export"]);
            if flag("force") {
                say(&["--force"]);
            }
            Reads::Prose
        }
        Asks::FromKicad => {
            say(&["from-kicad"]);
            Reads::Prose
        }
    };
    // Joined with `=` and the path put after `--`, so a value that begins with
    // a dash stays a value.
    for name in ["preset", "house", "output"] {
        if let Some(value) = text(name) {
            say(&[&format!("--{name}={value}")]);
        }
    }
    say(&["--", file]);
    Ok(Prepared::Job(Job { arguments, reads }))
}

impl Job {
    pub fn start(&self) -> std::io::Result<Child> {
        Command::new(std::env::current_exe()?)
            .args(&self.arguments)
            // Stdin belongs to the protocol. A command that read from it would
            // eat the client's next request.
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("NO_COLOR", "1")
            .spawn()
    }

    /// The result of a finished command: what it printed on stdout, what it
    /// noted on stderr, and whether it left with a zero.
    pub fn report(&self, succeeded: bool, said: &str, noted: &str) -> Value {
        if let Reads::Prose = self.reads {
            let all = [noted.trim(), said.trim()].join("\n");
            return if succeeded { prose(&all) } else { failed(&all) };
        }
        // `check` leaves with a one when the board has violations, and that is
        // an answer. No JSON is the sign that there was nothing to answer with.
        let Ok(mut report) = serde_json::from_str::<Value>(said) else {
            return failed(&[noted.trim(), said.trim()].join("\n"));
        };
        match &self.reads {
            Reads::Violations { kind, limit } => shorten(&mut report, kind.as_deref(), *limit),
            Reads::Model => report = gathered(&report),
            Reads::Json | Reads::Prose => {}
        }
        if !noted.trim().is_empty() {
            report["notes"] = json!(capped(noted));
        }
        json!({
            "content": [{ "type": "text", "text": report.to_string() }],
            "structuredContent": report,
            "isError": false,
        })
    }
}

fn prose(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": capped(text) }], "isError": false })
}

/// A result that says what went wrong, for the model to read and mend.
pub fn failed(why: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": capped(why) }], "isError": true })
}

/// The beginning and the end of a text too long to pass on whole, on line
/// boundaries where there are any.
fn capped(text: &str) -> String {
    let text = text.trim();
    let length = text.chars().count();
    if length <= TEXT {
        return text.to_string();
    }
    let at = |index: usize| {
        text.char_indices()
            .nth(index)
            .map_or(text.len(), |(byte, _)| byte)
    };
    let head = &text[..at(TEXT / 2)];
    let tail = &text[at(length - TEXT / 2)..];
    let head = head.rfind('\n').map_or(head, |end| &head[..end]);
    let tail = tail.find('\n').map_or(tail, |start| &tail[start + 1..]);
    let left_out = length - head.chars().count() - tail.chars().count();
    format!("{head}\n[... {left_out} characters left out ...]\n{tail}")
}

/// Keep the violations asked for, and say how many there were.
///
/// `summary` and `ok` are about the whole board and stay that way: a list cut
/// to one kind must not read as a board with one kind of fault.
fn shorten(report: &mut Value, kind: Option<&str>, limit: usize) {
    let Some(rows) = report.get_mut("violations").and_then(Value::as_array_mut) else {
        return;
    };
    if let Some(kind) = kind {
        rows.retain(|row| row["kind"] == kind);
    }
    let matching = rows.len();
    rows.truncate(limit);
    let listed = rows.len();
    report["violations_matching"] = json!(matching);
    report["violations_listed"] = json!(listed);
}

/// The model by net, in millimetres, with the copper counted.
///
/// `parse` prints every segment of every trace in nanometres, which is what a
/// program wants. What an agent asks is which pins are on `VCC` and where `U1`
/// sits, in the unit the file it is editing is written in.
fn gathered(model: &Value) -> Value {
    let mm = |value: &Value| value.as_i64().map(|nm| nm as f64 / 1e6);
    let rows = |name: &str| model[name].as_array().cloned().unwrap_or_default();

    let mut pins: Map<String, Value> = Map::new();
    for net in rows("nets") {
        if let Some(name) = net["name"].as_str() {
            pins.insert(name.to_string(), json!([]));
        }
    }
    let mut components = Vec::new();
    for part in rows("components") {
        for pin in part["pins"].as_array().into_iter().flatten() {
            if let (Some(refdes), Some(number), Some(net)) = (
                part["refdes"].as_str(),
                pin["pin"].as_str(),
                pin["net"].as_str(),
            ) {
                let on_net = pins.entry(net).or_insert_with(|| json!([]));
                if let Some(on_net) = on_net.as_array_mut() {
                    on_net.push(json!(format!("{refdes}.{number}")));
                }
            }
        }
        components.push(json!({
            "refdes": part["refdes"],
            "value": part["value"],
            "footprint": part["footprint"],
            "footprint_known": part["footprint_known"],
            "x_mm": mm(&part["x_nm"]),
            "y_mm": mm(&part["y_nm"]),
            "rotation_deg": part["rotation_deg"],
        }));
    }
    for on_net in pins.values_mut().filter_map(Value::as_array_mut) {
        on_net.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    }
    let board = Some(&model["board"])
        .filter(|board| board.is_object())
        .map(|board| {
            json!({
                "name": board["name"],
                "width_mm": mm(&board["width_nm"]),
                "height_mm": mm(&board["height_nm"]),
                "layers": board["layers"],
            })
        });
    json!({
        "board": board,
        "components": components,
        "nets": pins,
        "traces": rows("traces").len(),
        "vias": rows("vias").len(),
        "zones": rows("zones").len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(tool: &str, given: Value) -> Vec<String> {
        let given = given.as_object().expect("arguments are an object").clone();
        match prepare(named(tool).expect("a tool"), &given) {
            Ok(Prepared::Job(job)) => job.arguments,
            Ok(Prepared::Answer(_)) => panic!("no command was needed"),
            Err(why) => panic!("{why}"),
        }
    }

    #[test]
    fn a_value_that_begins_with_a_dash_stays_a_value() {
        let words = command("export", json!({ "file": "--force", "output": "-x" }));
        assert_eq!(words, ["export", "--output=-x", "--", "--force"]);
    }

    #[test]
    fn a_long_text_keeps_both_ends_and_says_what_it_left_out() {
        let long: String = (0..5000).map(|n| format!("row µ {n}\n")).collect();
        let short = capped(&long);
        assert!(short.starts_with("row µ 0\n"));
        assert!(short.ends_with("row µ 4999"));
        assert!(short.contains("characters left out"));
        assert!(short.chars().count() <= TEXT + 60);
        assert_eq!(capped("two\nlines\n"), "two\nlines");
    }

    #[test]
    fn a_list_cut_short_says_how_many_there_were() {
        let row = |kind: &str| json!({ "kind": kind });
        let mut report = json!({
            "ok": false,
            "summary": { "clearance": 3, "unrouted-pin": 1 },
            "violations": [row("clearance"), row("clearance"), row("clearance"), row("unrouted-pin")],
        });
        shorten(&mut report, Some("clearance"), 2);
        assert_eq!(report["violations_matching"], 3);
        assert_eq!(report["violations_listed"], 2);
        assert_eq!(report["violations"].as_array().map(Vec::len), Some(2));
        assert_eq!(report["summary"]["unrouted-pin"], 1);
    }
}
