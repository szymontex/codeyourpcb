//! `cypcb mcp`, driven the way an agent's program drives it.
//!
//! `cargo test -p cypcb-cli --test the_mcp_server_answers`
//!
//! Each test starts the binary, writes JSON-RPC lines to its stdin and reads
//! the answers off its stdout. Every line that comes back is parsed, so prose
//! on stdout - which a client takes for a broken message - fails whichever
//! test happened to be reading.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// A board whose routing takes far longer than any test here waits.
const SLOW_BOARD: &str = "tests/fixtures/benchmark/multi_ic.kicad_pcb";

/// Long enough for a debug build on a machine that is busy with other tests.
const PATIENCE: Duration = Duration::from_secs(60);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("the crate sits two levels below the repo root")
        .to_path_buf()
}

struct Client {
    server: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next: u64,
}

impl Client {
    fn start() -> Self {
        let mut server = Command::new(env!("CARGO_BIN_EXE_cypcb"))
            .arg("mcp")
            .current_dir(repo_root())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the binary runs");
        let stdout = server.stdout.take().expect("stdout is piped");
        let (said, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if said.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            stdin: server.stdin.take(),
            server,
            lines,
            next: 0,
        }
    }

    /// A client that has shaken hands, as every client did until 2026.
    fn connected() -> Self {
        let mut client = Self::start();
        let hello = client.ask(
            "initialize",
            json!({
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            }),
        );
        assert_eq!(hello["result"]["protocolVersion"], "2025-11-25", "{hello}");
        client.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        client
    }

    fn send_raw(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin is open");
        writeln!(stdin, "{line}").expect("the server is listening");
        stdin.flush().expect("the server is listening");
    }

    fn send(&mut self, message: &Value) {
        self.send_raw(&message.to_string());
    }

    fn hear(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(PATIENCE)
            .expect("the server answers");
        serde_json::from_str(&line).unwrap_or_else(|error| {
            panic!("stdout carries messages and nothing else: {error}\n{line}")
        })
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let answer = self.hear();
        assert_eq!(answer["id"], id, "{answer}");
        assert_eq!(answer["jsonrpc"], "2.0", "{answer}");
        answer
    }

    /// The result of a tool, whether it worked or not.
    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let answer = self.ask(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        assert!(answer["result"].is_object(), "{answer}");
        answer["result"].clone()
    }

    fn start_slow_route(&mut self, id: &str, output: &Path) {
        self.send(&json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": "route", "arguments": { "file": SLOW_BOARD, "output": output } },
        }));
    }

    fn cancel(&mut self, id: &str) {
        self.send(&json!({
            "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id },
        }));
    }

    /// The commands this server is running now.
    #[cfg(target_os = "linux")]
    fn commands(&self) -> Vec<u32> {
        let server = self.server.id().to_string();
        cypcb_fixtures::tree::written_entries("/proc")
            .expect("/proc is there")
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
            .filter(|pid| running_under(*pid).is_some_and(|parent| parent == server))
            .collect()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.stdin.take());
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

/// The parent of a process that is running, and nothing for one that has died
/// and waits to be collected.
#[cfg(target_os = "linux")]
fn running_under(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut fields = stat[stat.rfind(')')? + 1..].split_whitespace();
    let state = fields.next()?;
    (state != "Z").then(|| fields.next().map(str::to_string))?
}

#[cfg(target_os = "linux")]
fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("a result carries text: {result}"))
}

/// What a request of the 2026 generation carries.
fn meta(version: &str) -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": version,
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

#[test]
fn a_client_that_never_shakes_hands_is_served() {
    let mut client = Client::start();
    let found = client.ask("server/discover", json!({ "_meta": meta("2026-07-28") }));
    let found = &found["result"];
    assert_eq!(found["resultType"], "complete", "{found}");
    assert_eq!(found["supportedVersions"][0], "2026-07-28");
    assert!(found["capabilities"]["tools"].is_object(), "{found}");
    assert!(found["ttlMs"].is_u64(), "{found}");
    assert_eq!(
        found["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "cypcb"
    );

    let listed = client.ask("tools/list", json!({ "_meta": meta("2026-07-28") }));
    assert_eq!(listed["result"]["resultType"], "complete", "{listed}");
    assert_eq!(listed["result"]["cacheScope"], "public", "{listed}");

    let called = client.ask(
        "tools/call",
        json!({
            "name": "check",
            "arguments": { "file": "examples/supply-island.cypcb" },
            "_meta": meta("2026-07-28"),
        }),
    );
    assert_eq!(called["result"]["resultType"], "complete", "{called}");
    assert_eq!(called["result"]["structuredContent"]["ok"], true);
}

#[test]
fn a_request_in_no_version_or_an_unknown_one_is_told_which_are_spoken() {
    let mut client = Client::start();
    let unsaid = client.ask("tools/list", json!({}));
    assert_eq!(unsaid["error"]["code"], -32602, "{unsaid}");
    let why = unsaid["error"]["message"].as_str().expect("a message");
    assert!(
        why.contains("2026-07-28") && why.contains("2025-11-25"),
        "{why}"
    );

    let unknown = client.ask("tools/list", json!({ "_meta": meta("1900-01-01") }));
    assert_eq!(unknown["error"]["code"], -32022, "{unknown}");
    assert_eq!(unknown["error"]["data"]["requested"], "1900-01-01");
    assert_eq!(unknown["error"]["data"]["supported"][0], "2026-07-28");

    let half = json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } });
    let half = client.ask("tools/list", half);
    assert_eq!(half["error"]["code"], -32602, "capabilities are required");
}

#[test]
fn a_handshake_settles_on_a_version_the_client_can_read() {
    for (asked, settled) in [
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2024-11-05"),
        ("2999-01-01", "2025-11-25"),
    ] {
        let mut client = Client::start();
        let hello = client.ask(
            "initialize",
            json!({ "protocolVersion": asked, "capabilities": {} }),
        );
        assert_eq!(hello["result"]["protocolVersion"], settled, "for {asked}");
        assert!(
            hello["result"].get("resultType").is_none(),
            "that field is younger than this client: {hello}"
        );
        let listed = client.ask("tools/list", json!({}));
        assert!(listed["result"]["tools"].is_array(), "{listed}");
    }
}

#[test]
fn a_message_that_is_not_one_is_refused_and_the_next_is_answered() {
    let mut client = Client::connected();
    for (line, code) in [
        ("{nope", -32700),
        ("[]", -32600),
        (r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":7}"#, -32600),
        (r#"{"id":7,"method":"ping"}"#, -32600),
        (
            r#"{"jsonrpc":"2.0","id":7,"method":"ping","params":[]}"#,
            -32602,
        ),
        (
            r#"{"jsonrpc":"2.0","id":7,"method":"resources/list"}"#,
            -32601,
        ),
    ] {
        client.send_raw(line);
        let answer = client.hear();
        assert_eq!(answer["error"]["code"], code, "{line} got {answer}");
    }
    // Nothing is owed for these: a notification, a blank line, an answer to a
    // question nobody asked.
    client.send_raw(r#"{"jsonrpc":"2.0","method":"notifications/anything"}"#);
    client.send_raw("");
    client.send_raw(r#"{"jsonrpc":"2.0","id":9,"result":{}}"#);
    let alive = client.ask("ping", json!({}));
    assert_eq!(alive["result"], json!({}));
}

#[test]
fn check_says_what_the_command_says() {
    let printed = Command::new(env!("CARGO_BIN_EXE_cypcb"))
        .args(["check", "-o", "json", "examples/drc-test.cypcb"])
        .current_dir(repo_root())
        .output()
        .expect("the binary runs");
    let printed: Value = serde_json::from_slice(&printed.stdout).expect("the report is JSON");
    let all = printed["violations"].as_array().expect("violations").len();
    assert!(all > 3, "the example is there to have violations");

    let mut client = Client::connected();
    let whole = client.call("check", json!({ "file": "examples/drc-test.cypcb" }));
    assert_eq!(
        whole["isError"], false,
        "violations are an answer, not a failure"
    );
    let report = &whole["structuredContent"];
    for field in ["ok", "preset", "summary", "violations", "file", "checked"] {
        assert_eq!(report[field], printed[field], "{field}");
    }
    let in_text: Value = serde_json::from_str(text(&whole)).expect("the text is the same JSON");
    assert_eq!(&in_text, report);

    let some = client.call(
        "check",
        json!({ "file": "examples/drc-test.cypcb", "kind": "unconnected-pin", "limit": 2 }),
    );
    let some = &some["structuredContent"];
    assert_eq!(some["violations_listed"], 2);
    assert_eq!(
        some["violations_matching"],
        printed["summary"]["unconnected-pin"]
    );
    assert_eq!(some["violations"][0]["kind"], "unconnected-pin");
    assert_eq!(
        some["summary"], printed["summary"],
        "the summary is the board's"
    );
}

#[test]
fn a_file_that_cannot_be_read_is_an_answer_the_model_can_act_on() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-mcp-unread");
    let broken = dir.join("broken.cypcb");
    std::fs::write(&broken, "version 1\nboard b {\n    size 10mm\n}\n").expect("writable");

    let mut client = Client::connected();
    let result = client.call("check", json!({ "file": broken }));
    assert_eq!(result["isError"], true, "{result}");
    assert!(text(&result).contains("30mm x 20mm"), "{result}");
    assert!(
        !text(&result).contains('\u{1b}'),
        "no colours in a message: {result}"
    );

    let missing = client.call("check", json!({ "file": "not-there.cypcb" }));
    assert_eq!(missing["isError"], true);
    assert!(text(&missing).contains("not-there.cypcb"), "{missing}");
}

#[test]
fn a_call_made_wrong_says_how_to_make_it_right() {
    let mut client = Client::connected();
    for (arguments, hint) in [
        (json!({}), "needs `file`"),
        (json!({ "file": "a", "presett": "b" }), "`preset`"),
        (json!({ "file": 3 }), "some text"),
        (json!({ "file": " " }), "some text"),
        (json!({ "file": "a", "limit": -1 }), "whole number"),
    ] {
        let result = client.call("check", arguments.clone());
        assert_eq!(result["isError"], true, "{arguments}");
        assert!(
            text(&result).contains(hint),
            "{arguments}: {}",
            text(&result)
        );
    }
    let unknown = client.ask("tools/call", json!({ "name": "solder" }));
    assert_eq!(unknown["error"]["code"], -32602, "{unknown}");
}

#[test]
fn describe_gives_the_pins_on_a_net_and_the_places_in_millimetres() {
    let mut client = Client::connected();
    let result = client.call(
        "describe",
        json!({ "file": "examples/supply-island.cypcb" }),
    );
    let board = &result["structuredContent"];
    assert_eq!(board["board"]["width_mm"], 40.0, "{board}");
    assert_eq!(board["board"]["layers"], 2);
    assert_eq!(board["nets"]["VCC"], json!(["J1.1", "J2.1"]));
    assert_eq!(board["zones"], 2);
    let first = &board["components"][0];
    assert_eq!(
        (&first["refdes"], &first["x_mm"], &first["y_mm"]),
        (&json!("J1"), &json!(12.0), &json!(15.0))
    );

    let kicad = client.call("describe", json!({ "file": SLOW_BOARD }));
    assert!(
        kicad["structuredContent"]["component_count"]
            .as_u64()
            .unwrap_or(0)
            > 1,
        "{kicad}"
    );
}

#[test]
fn a_board_goes_from_routed_to_files() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-mcp-loop");
    let routed = dir.join("routed.cypcb");
    let files = dir.join("out");
    let mut client = Client::connected();

    let laid = client.call(
        "route",
        json!({ "file": "examples/blink.cypcb", "fast": true, "output": routed }),
    );
    assert_eq!(laid["isError"], false, "{laid}");
    assert!(
        text(&laid).contains("routed.cypcb"),
        "it names the file: {laid}"
    );
    let described = client.call("describe", json!({ "file": routed }));
    assert!(
        described["structuredContent"]["traces"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );

    let scored = client.call("score", json!({ "file": routed }));
    assert_eq!(scored["structuredContent"]["unrouted_pins"], 0, "{scored}");

    let written = client.call("export", json!({ "file": routed, "output": files }));
    assert_eq!(written["isError"], false, "{written}");
    assert!(files.join("gerber/routed-F_Cu.gbr").is_file());

    let shorted = client.call(
        "export",
        json!({ "file": "examples/drc-test.cypcb", "output": dir.join("no") }),
    );
    assert_eq!(shorted["isError"], true, "a shorted board is refused");
    assert!(!dir.join("no").exists());
}

#[test]
fn the_language_is_read_a_section_at_a_time() {
    let mut client = Client::connected();
    let contents = client.call("language", json!({}));
    assert!(
        text(&contents).contains("- Zone Definition"),
        "the sections"
    );
    assert!(text(&contents).contains("board blink"), "and a whole board");

    let pours = client.call("language", json!({ "section": "two pours" }));
    assert!(text(&pours).contains("priority 1"), "{pours}");
    assert!(
        !text(&pours).contains("### Stitching"),
        "and not the next one"
    );

    let none = client.call("language", json!({ "section": "soldering iron" }));
    assert_eq!(none["isError"], true);
    assert!(
        text(&none).contains("- Zone Definition"),
        "it says what there is"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_cancelled_route_stops_and_is_never_answered() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-mcp-cancel");
    let mut client = Client::connected();
    client.start_slow_route("slow", &dir.join("a.kicad_pcb"));
    until("the route starting", || client.commands().len() == 1);

    let meanwhile = client.ask("ping", json!({}));
    assert_eq!(
        meanwhile["result"],
        json!({}),
        "a route does not hold the line"
    );

    client.start_slow_route("slow", &dir.join("b.kicad_pcb"));
    let twice = client.hear();
    assert_eq!(twice["error"]["code"], -32600, "one id, one call: {twice}");

    client.cancel("slow");
    until("the route stopping", || client.commands().is_empty());
    let quiet = client.lines.recv_timeout(Duration::from_millis(300));
    assert_eq!(
        quiet,
        Err(RecvTimeoutError::Timeout),
        "nothing is said for it"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_fifth_board_at_once_is_turned_away_and_taken_when_there_is_room() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-mcp-many");
    let mut client = Client::connected();
    let ids = ["a", "b", "c", "d"];
    for id in ids {
        client.start_slow_route(id, &dir.join(id));
    }
    let fifth = client.call("check", json!({ "file": "examples/supply-island.cypcb" }));
    assert_eq!(fifth["isError"], true, "{fifth}");
    assert!(text(&fifth).contains("4 calls"), "{fifth}");

    for id in ids {
        client.cancel(id);
    }
    let room = client.call("check", json!({ "file": "examples/supply-island.cypcb" }));
    assert_eq!(room["isError"], false, "{room}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_client_that_leaves_takes_its_route_with_it() {
    let dir = cypcb_fixtures::scratch_dir("cypcb-mcp-leave");
    let mut client = Client::connected();
    client.start_slow_route("slow", &dir.join("a.kicad_pcb"));
    until("the route starting", || client.commands().len() == 1);
    let route = client.commands()[0];

    drop(client.stdin.take());
    until(
        "the server leaving",
        || matches!(client.server.try_wait(), Ok(Some(status)) if status.success()),
    );
    // Now, not soon: a route left alone dies of its closed stderr when it next
    // has something to say, and until then it holds a core for nobody.
    assert_eq!(running_under(route), None, "the route outlived the server");
}

/// `docs/mcp.md` against the server: every tool and every argument is in its
/// table, and the table has no row the server does not answer.
#[test]
fn the_page_lists_the_tools_there_are() {
    let page = std::fs::read_to_string(repo_root().join("docs/mcp.md")).expect("the page is there");
    let mut written: Vec<String> = page
        .lines()
        .filter(|line| line.starts_with("| `"))
        .map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            format!("{} {}", cells[1], cells[2])
        })
        .collect();
    written.sort();

    let mut client = Client::connected();
    let listed = client.ask("tools/list", json!({}));
    let mut there: Vec<String> = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| {
            let schema = &tool["inputSchema"];
            let needed = schema["required"].as_array().cloned().unwrap_or_default();
            let mut arguments: Vec<String> = schema["properties"]
                .as_object()
                .expect("properties")
                .keys()
                .map(|name| {
                    let star = if needed.contains(&json!(name)) {
                        ""
                    } else {
                        "?"
                    };
                    format!("`{name}{star}`")
                })
                .collect();
            arguments.sort();
            format!(
                "`{}` {}",
                tool["name"].as_str().expect("a name"),
                arguments.join(" ")
            )
        })
        .collect();
    there.sort();
    assert_eq!(written, there);
}
