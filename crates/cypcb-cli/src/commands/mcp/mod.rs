//! `cypcb mcp` - the command line, spoken to by an agent.
//!
//! The Model Context Protocol over stdio: one JSON-RPC message per line in on
//! stdin, one per line out on stdout, and nothing else on stdout ever.
//!
//! Two generations of the protocol are in use and they open differently. Up to
//! 2025-11-25 a client shakes hands with `initialize` and the connection
//! remembers the version. From 2026-07-28 there is no handshake: every request
//! carries its version in `params._meta`, and `server/discover` says what the
//! server speaks. A server that knows one of the two is a server half the
//! clients cannot open, so this one answers both, request by request.
//!
//! What a tool *does* is in [`tools`]. This file is the wire: reading lines,
//! refusing what is malformed with the code the specification gives it,
//! cancelling, and leaving when the client closes stdin.

mod language;
mod tools;

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::process::Child;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use clap::Args;
use miette::{IntoDiagnostic, Result};
use serde_json::{json, Map, Value};

/// The version that carries itself in every request.
const PER_REQUEST: &str = "2026-07-28";

/// The versions that open with `initialize`, newest first.
///
/// 2025-03-26 is missing on purpose: it alone requires a server to accept
/// batches, and no version after it has them.
const HANDSHAKE: [&str; 3] = ["2025-11-25", "2025-06-18", "2024-11-05"];

const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const UNSUPPORTED_VERSION: i64 = -32022;

/// How long a client may keep the answer to a question whose answer is
/// compiled into this binary: an hour.
const CONSTANT_FOR_MS: u64 = 3_600_000;

/// How many boards are worked on at once. The router already uses every core it
/// is given, so a fifth call would only make the other four slower.
const CALLS_AT_ONCE: usize = 4;

/// How long calls still running may take to finish once stdin is closed.
///
/// A client that closes stdin has left, and a route it asked for would go on
/// for minutes with nobody to read it. A check takes milliseconds, and a shell
/// pipeline closes stdin the moment it has written its last line.
const GRACE: Duration = Duration::from_secs(1);

/// Serve the board commands to an AI agent over the Model Context Protocol.
#[derive(Args)]
pub struct McpCommand {}

impl McpCommand {
    /// Answer until the client closes stdin.
    pub fn run(&self) -> Result<()> {
        let mut server = Server::default();
        let mut stdin = std::io::stdin().lock();
        let mut line = Vec::new();
        loop {
            line.clear();
            if stdin.read_until(b'\n', &mut line).into_diagnostic()? == 0 {
                break;
            }
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            match serde_json::from_slice::<Value>(&line) {
                Ok(message) => server.hear(&message),
                Err(error) => say(&refusal(
                    &Value::Null,
                    Refused::new(PARSE_ERROR, format!("not a JSON message: {error}")),
                )),
            }
        }
        server.leave();
        Ok(())
    }
}

/// Why a request got no result.
struct Refused {
    code: i64,
    message: String,
    data: Option<Value>,
}

impl Refused {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }
}

/// Which generation of the protocol one request was made in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Era {
    Handshake,
    PerRequest,
}

/// A command working on a board for a request nobody has answered yet.
struct Running {
    child: Mutex<Child>,
}

/// The calls in flight, by the request's id as it was written - `1` and `"1"`
/// are two ids.
type InFlight = Arc<Mutex<HashMap<String, Arc<Running>>>>;

#[derive(Default)]
struct Server {
    shook_hands: bool,
    in_flight: InFlight,
}

/// A lock whose holder panicked still guards good data here: every section is
/// one insert, one removal or one write.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One message, one line.
///
/// A write that fails means the client is gone, and the read loop finds that
/// out for itself.
fn say(message: &Value) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{message}").and_then(|()| stdout.flush());
}

fn refusal(id: &Value, refused: Refused) -> Value {
    let mut error = json!({ "code": refused.code, "message": refused.message });
    if let Some(data) = refused.data {
        error["data"] = data;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

fn server_info() -> Value {
    json!({
        "name": "cypcb",
        "title": "CodeYourPCB",
        "version": env!("CARGO_PKG_VERSION"),
    })
}

/// A result in the shape its generation expects.
fn answer(id: &Value, era: Era, mut result: Value) -> Value {
    if era == Era::PerRequest {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ SERVER_KEY: server_info() });
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// Say how long an answer that never changes may be kept.
fn constant(mut result: Value) -> Value {
    result["ttlMs"] = json!(CONSTANT_FOR_MS);
    result["cacheScope"] = json!("public");
    result
}

fn versions() -> Vec<&'static str> {
    std::iter::once(PER_REQUEST).chain(HANDSHAKE).collect()
}

/// The version a handshake settles on.
///
/// The one asked for when it is known. Otherwise the newest that is not newer
/// than it, because a client reads what came before it and not what came
/// after; and the oldest for a client older than all of them.
fn settle(asked: &str) -> &'static str {
    HANDSHAKE
        .into_iter()
        .find(|known| *known <= asked)
        .unwrap_or(HANDSHAKE[HANDSHAKE.len() - 1])
}

impl Server {
    fn hear(&mut self, message: &Value) {
        let Some(message) = message.as_object() else {
            let why = "a message is one JSON object; batches are not part of any version \
                       this server speaks";
            say(&refusal(&Value::Null, Refused::new(INVALID_REQUEST, why)));
            return;
        };
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // An answer to a question this server never asks, or not JSON-RPC.
            if !(message.contains_key("result") || message.contains_key("error")) {
                let id = message.get("id").cloned().unwrap_or_default();
                say(&refusal(
                    &id,
                    Refused::new(INVALID_REQUEST, "a request names its `method`"),
                ));
            }
            return;
        };
        let empty = Map::new();
        let params = match message.get("params") {
            None => Some(&empty),
            Some(params) => params.as_object(),
        };

        // No id is a notification, and a notification is never answered.
        let Some(id) = message.get("id") else {
            if method == "notifications/cancelled" {
                self.cancel(params.and_then(|params| params.get("requestId")));
            }
            return;
        };
        if !(id.is_string() || id.is_i64() || id.is_u64()) {
            say(&refusal(
                &Value::Null,
                Refused::new(INVALID_REQUEST, "an `id` is a string or a whole number"),
            ));
            return;
        }
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            say(&refusal(
                id,
                Refused::new(INVALID_REQUEST, "`jsonrpc` is \"2.0\""),
            ));
            return;
        }
        let Some(params) = params else {
            say(&refusal(
                id,
                Refused::new(INVALID_PARAMS, "`params` is an object"),
            ));
            return;
        };

        let outcome = self
            .era_of(method, params)
            .and_then(|era| Ok(self.handle(id, method, params, era)?.map(|r| (era, r))));
        match outcome {
            Ok(Some((era, result))) => say(&answer(id, era, result)),
            Ok(None) => {} // A command is running; its thread answers.
            Err(refused) => say(&refusal(id, refused)),
        }
    }

    fn era_of(&self, method: &str, params: &Map<String, Value>) -> Result<Era, Refused> {
        let meta = params.get("_meta").and_then(Value::as_object);
        let Some(version) = meta.and_then(|meta| meta.get(VERSION_KEY)) else {
            if self.shook_hands || matches!(method, "initialize" | "ping") {
                return Ok(Era::Handshake);
            }
            return Err(Refused::new(
                INVALID_PARAMS,
                format!(
                    "`{method}` came before `initialize` and without `_meta[\"{VERSION_KEY}\"]`. \
                     This server speaks {}; the first states itself in every request, the \
                     others open with `initialize`",
                    versions().join(", ")
                ),
            ));
        };
        if version.as_str() != Some(PER_REQUEST) {
            return Err(Refused {
                data: Some(json!({ "supported": versions(), "requested": version })),
                ..Refused::new(UNSUPPORTED_VERSION, "Unsupported protocol version")
            });
        }
        if !meta
            .and_then(|meta| meta.get(CAPABILITIES_KEY))
            .is_some_and(Value::is_object)
        {
            return Err(Refused::new(
                INVALID_PARAMS,
                format!("`_meta[\"{CAPABILITIES_KEY}\"]` is required and is an object"),
            ));
        }
        Ok(Era::PerRequest)
    }

    /// The result, or nothing when a command was started to find it.
    fn handle(
        &mut self,
        id: &Value,
        method: &str,
        params: &Map<String, Value>,
        era: Era,
    ) -> Result<Option<Value>, Refused> {
        match (method, era) {
            ("initialize", Era::Handshake) => {
                let asked = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        Refused::new(INVALID_PARAMS, "`initialize` states a `protocolVersion`")
                    })?;
                self.shook_hands = true;
                Ok(Some(json!({
                    "protocolVersion": settle(asked),
                    "capabilities": { "tools": {} },
                    "serverInfo": server_info(),
                    "instructions": tools::INSTRUCTIONS,
                })))
            }
            ("ping", Era::Handshake) => Ok(Some(json!({}))),
            ("server/discover", Era::PerRequest) => Ok(Some(constant(json!({
                "supportedVersions": versions(),
                "capabilities": { "tools": {} },
                "instructions": tools::INSTRUCTIONS,
            })))),
            ("tools/list", _) => {
                let list = json!({ "tools": tools::listed() });
                Ok(Some(match era {
                    Era::PerRequest => constant(list),
                    Era::Handshake => list,
                }))
            }
            ("tools/call", _) => self.call(id, params, era),
            _ => Err(Refused::new(
                METHOD_NOT_FOUND,
                format!("no method `{method}`"),
            )),
        }
    }

    fn call(
        &mut self,
        id: &Value,
        params: &Map<String, Value>,
        era: Era,
    ) -> Result<Option<Value>, Refused> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| Refused::new(INVALID_PARAMS, "`tools/call` names a tool"))?;
        let tool = tools::named(name)
            .ok_or_else(|| Refused::new(INVALID_PARAMS, format!("Unknown tool: {name}")))?;
        let empty = Map::new();
        let arguments = match params.get("arguments") {
            None => &empty,
            Some(arguments) => arguments
                .as_object()
                .ok_or_else(|| Refused::new(INVALID_PARAMS, "`arguments` is an object"))?,
        };

        // From here on a mistake is the model's to mend, so it comes back as a
        // result it reads rather than as an error its client may swallow.
        let job = match tools::prepare(tool, arguments) {
            Ok(tools::Prepared::Answer(result)) => return Ok(Some(result)),
            Ok(tools::Prepared::Job(job)) => job,
            Err(why) => return Ok(Some(tools::failed(&why))),
        };

        let key = id.to_string();
        let mut in_flight = locked(&self.in_flight);
        if in_flight.contains_key(&key) {
            return Err(Refused::new(
                INVALID_REQUEST,
                format!("the request with id {key} is still running"),
            ));
        }
        if in_flight.len() >= CALLS_AT_ONCE {
            return Ok(Some(tools::failed(&format!(
                "{CALLS_AT_ONCE} calls are still running, which is as many as this server \
                 works on at once. Wait for one of them, then ask again."
            ))));
        }
        let mut child = match job.start() {
            Ok(child) => child,
            Err(error) => {
                return Ok(Some(tools::failed(&format!(
                    "the `cypcb` command could not be started: {error}"
                ))))
            }
        };
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let running = Arc::new(Running {
            child: Mutex::new(child),
        });
        in_flight.insert(key.clone(), Arc::clone(&running));
        drop(in_flight);

        let (id, calls) = (id.clone(), Arc::clone(&self.in_flight));
        std::thread::spawn(move || {
            // Two pipes, two readers: a command that fills one while this end
            // waits on the other would never finish.
            let errors = std::thread::spawn(move || read_all(err));
            let said = read_all(out);
            let noted = errors.join().unwrap_or_default();
            // Both pipes are closed, so the command is gone or going, and
            // holding the lock here keeps no cancellation waiting.
            let status = locked(&running.child).wait();
            let result = match status {
                Ok(status) => job.report(status.success(), &said, &noted),
                Err(error) => tools::failed(&format!("the command was lost: {error}")),
            };
            // Answered and removed in one step. A call that is not there any
            // more was cancelled, and a cancelled request gets no answer.
            let mut calls = locked(&calls);
            if calls.contains_key(&key) {
                say(&answer(&id, era, result));
                calls.remove(&key);
            }
        });
        Ok(None)
    }

    fn cancel(&self, id: Option<&Value>) {
        let Some(id) = id else { return };
        if let Some(running) = locked(&self.in_flight).remove(&id.to_string()) {
            let _ = locked(&running.child).kill();
        }
    }

    /// Stdin is closed: finish what is nearly done and stop the rest.
    fn leave(&self) {
        let deadline = Instant::now() + GRACE;
        while Instant::now() < deadline && !locked(&self.in_flight).is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }
        for (_, running) in locked(&self.in_flight).drain() {
            let mut child = locked(&running.child);
            let _ = child.kill();
            // Gone before this process is, so nothing is left behind it.
            let _ = child.wait();
        }
    }
}

fn read_all(pipe: Option<impl Read>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::settle;

    #[test]
    fn a_handshake_never_settles_on_a_version_newer_than_the_one_asked_for() {
        assert_eq!(settle("2025-11-25"), "2025-11-25");
        assert_eq!(settle("2025-06-18"), "2025-06-18");
        assert_eq!(settle("2025-03-26"), "2024-11-05");
        assert_eq!(settle("2030-01-01"), "2025-11-25");
        assert_eq!(settle("2020-01-01"), "2024-11-05");
    }
}
