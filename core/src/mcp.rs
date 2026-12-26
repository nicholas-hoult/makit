//! `makit mcp` (#372): a stdio MCP server that lets another program (any MCP client) list makit's sessions, read their
//! latest reports, rename them, send them a message, and stop / resume / archive / delete them (#372).
//!
//! It is a thin client of the local session link (`~/.makit/link.sock`, #299), not a second door into makit: every call becomes one
//! link request, so the two switches in Settings → "Local session link" decide what works. Link off = no socket = every tool says so.
//! Second switch (reply / approve / stop) off = the write tools are refused by the link itself, not by a check here that could drift.
//!
//! Why stdio and not a loopback HTTP port: the client starts this process itself, so nothing listens. A `127.0.0.1` port can be
//! reached by every local process and by web pages (DNS rebinding), which the unix socket's file permissions are not exposed to.
//!
//! Hand-written JSON-RPC 2.0 over newline-delimited stdio: `initialize`, `notifications/*`, `ping`, `tools/list`, `tools/call`.
//! Anything else gets `-32601`. No state is kept between calls.

use serde_json::{json, Map, Value};
use std::io::{BufRead, Write};

/// The MCP revision answered when the client does not name one we should echo.
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// Largest answer a tool returns, in bytes. `get_session` drops the oldest transcript items to stay under it.
const MAX_REPLY: usize = 60_000;

/// Longest name `rename_session` accepts, in characters.
const MAX_NAME: usize = 80;

/// Longest message `send_message` accepts, in characters.
const MAX_TEXT: usize = 20_000;

const NOT_RUNNING: &str = "makit is not running, or its Local session link is off (makit → Settings → Local session link)";
const WRITE_OFF: &str = "writing is off: turn on the second switch (reply / approve / stop) under Settings → Local session link";

/// One request/response exchange with the local session link.
pub trait Link {
    /// `Err` only when the link cannot be reached at all. A refusal from the link itself is `Ok` with `"ok": false`.
    fn call(&self, req: &Value) -> Result<Value, String>;
}

/// The real link: one connection per call to `~/.makit/link.sock` (or to the given socket path, which tests use).
pub struct SocketLink(pub Option<std::path::PathBuf>);

#[cfg(unix)]
impl Link for SocketLink {
    fn call(&self, req: &Value) -> Result<Value, String> {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        let path = self.0.clone().or_else(crate::link::socket_path).ok_or_else(|| NOT_RUNNING.to_string())?;
        let mut s = UnixStream::connect(path).map_err(|_| NOT_RUNNING.to_string())?;
        let t = Some(std::time::Duration::from_secs(20));
        let _ = s.set_read_timeout(t);
        let _ = s.set_write_timeout(t);
        s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
        let _ = s.shutdown(std::net::Shutdown::Write);
        let mut reply = String::new();
        s.read_to_string(&mut reply).map_err(|e| e.to_string())?;
        serde_json::from_str(reply.trim()).map_err(|e| format!("bad reply from makit: {e}"))
    }
}

#[cfg(not(unix))]
impl Link for SocketLink {
    fn call(&self, _req: &Value) -> Result<Value, String> {
        let _ = &self.0;
        // The link socket is unix-only for now, so on other platforms it is "not there"
        Err(NOT_RUNNING.to_string())
    }
}

/// Entry point for `makit-native mcp`: serve stdin → stdout until the client closes it. Always exit code 0 unless stdio itself breaks.
pub fn mcp_cli() -> i32 {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    match serve(&SocketLink(None), stdin.lock(), stdout.lock()) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// Answer each input line (one JSON-RPC message) until EOF.
pub fn serve(link: &dyn Link, input: impl BufRead, mut out: impl Write) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = handle_message(link, &line) {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn rpc_error(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

/// One message in, the reply line out; `None` for a notification (no reply allowed).
pub fn handle_message(link: &dyn Link, line: &str) -> Option<String> {
    let Ok(msg) = serde_json::from_str::<Value>(line) else {
        return Some(rpc_error(&Value::Null, -32700, "parse error"));
    };
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or_default();
    // No id = notification (`notifications/initialized`, `notifications/cancelled`, ...): never answered
    let id = id?;
    let result = match method {
        "initialize" => {
            let asked = msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION);
            json!({
                "protocolVersion": asked,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "makit", "version": env!("CARGO_PKG_VERSION")},
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or_default();
            let empty = json!({});
            let args = msg.pointer("/params/arguments").unwrap_or(&empty);
            if !tools().iter().any(|t| t["name"] == name) {
                return Some(rpc_error(&id, -32602, &format!("unknown tool: {name}")));
            }
            match call_tool(link, name, args) {
                Ok(text) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
                Err(text) => json!({"content": [{"type": "text", "text": text}], "isError": true}),
            }
        }
        _ => return Some(rpc_error(&id, -32601, "method not found")),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
}

fn tools() -> Vec<Value> {
    vec![
        json!({
            "name": "list_sessions",
            "description": "List makit's coding sessions (Claude Code / Codex) with their state: busy, idle, waiting (for an answer or for an approval) or ended; the branch, folder and context use. Newest first.",
            "inputSchema": {"type": "object", "properties": {
                "running_only": {"type": "boolean", "description": "Only sessions that are running now"},
                "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "Default 50"},
                "include_archived": {"type": "boolean", "description": "Also list archived sessions (marked archived: true); left out by default"},
            }},
            "annotations": {"title": "List sessions", "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        json!({
            "name": "get_session",
            "description": "One session's row plus the tail of its conversation: the latest reports, and the sub-agent tasks it started (they appear as tool-call items in the conversation).",
            "inputSchema": {"type": "object", "properties": {
                "session_id": {"type": "string"},
                "tail": {"type": "integer", "minimum": 1, "maximum": 100, "description": "How many of the newest conversation items, default 20"},
            }, "required": ["session_id"]},
            "annotations": {"title": "Read a session", "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        json!({
            "name": "rename_session",
            "description": "Rename a running Claude Code session that is idle (it is carried out as the session's own /rename command). Needs makit's reply / approve / stop switch on.",
            "inputSchema": {"type": "object", "properties": {
                "session_id": {"type": "string"},
                "name": {"type": "string", "description": "One line, at most 80 characters"},
            }, "required": ["session_id", "name"]},
            "annotations": {"title": "Rename a session", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false},
        }),
        json!({
            "name": "send_message",
            "description": "Type a message into a session, as if the user wrote it: it gives that session work or nudges it. The session acts on it, so this has side effects. Needs makit's reply / approve / stop switch on. Refused while the session waits for an approval.",
            "inputSchema": {"type": "object", "properties": {
                "session_id": {"type": "string"},
                "text": {"type": "string", "description": "At most 20000 characters"},
            }, "required": ["session_id", "text"]},
            "annotations": {"title": "Send a message to a session", "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false},
        }),
        write_tool("stop_session", "Stop a running session's process (the tab stays, like the sidebar's Stop). A session that is busy or waiting is refused unless force is true.", "Stop a session",
            json!({"session_id": {"type": "string"}, "force": {"type": "boolean", "description": "Stop even though it is busy or waiting; default false"}}), &["session_id"], true),
        write_tool("resume_session", "Resume an ended or stopped session so it runs again (opens or reuses its tab). A session that already runs is answered ok with already_running.", "Resume a session",
            json!({"session_id": {"type": "string"}, "allow_new_tab": {"type": "boolean", "description": "Open a new tab when there is none to reuse; default true"}, "permission_mode": {"type": "string", "description": "Claude Code only, e.g. default, acceptEdits, plan"}}), &["session_id"], false),
        write_tool("archive_session", "Archive a session that is not running (it leaves the default list; nothing is deleted).", "Archive a session",
            json!({"session_id": {"type": "string"}}), &["session_id"], true),
        write_tool("unarchive_session", "Take a session out of the archive.", "Unarchive a session",
            json!({"session_id": {"type": "string"}}), &["session_id"], true),
        write_tool("delete_session", "Delete a session that is not running: its conversation is moved to makit's trash (~/.makit/trash) and can be brought back with restore_deleted_session for 30 days. A running, busy or waiting session is refused.", "Delete a session",
            json!({"session_id": {"type": "string"}}), &["session_id"], true),
        write_tool("restore_deleted_session", "Bring a deleted session back from the trash (within 30 days).", "Restore a deleted session",
            json!({"session_id": {"type": "string"}}), &["session_id"], true),
    ]
}

/// A tool that changes something. All of them are marked destructive (the client asks the user before running one), and all need the
/// link's write switch.
fn write_tool(name: &str, description: &str, title: &str, props: Value, required: &[&str], idempotent: bool) -> Value {
    json!({
        "name": name,
        "description": format!("{description} Needs makit's reply / approve / stop switch on."),
        "inputSchema": {"type": "object", "properties": props, "required": required},
        "annotations": {"title": title, "readOnlyHint": false, "destructiveHint": true, "idempotentHint": idempotent, "openWorldHint": false},
    })
}

/// The link's `ok: false` answer as a tool error text.
fn link_failure(reply: &Value) -> String {
    let e = reply.get("error").and_then(Value::as_str).unwrap_or("request failed");
    if e == "write disabled" {
        WRITE_OFF.to_string()
    } else if reply.get("reason").and_then(Value::as_str) == Some("needs_force") {
        format!("{e} (the session is busy or waiting; pass force: true to do it anyway)")
    } else {
        e.to_string()
    }
}

/// `link.call` with the link's own refusals folded into `Err`.
fn ask(link: &dyn Link, req: Value) -> Result<Value, String> {
    let reply = link.call(&req)?;
    if reply.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(reply)
    } else {
        Err(link_failure(&reply))
    }
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or_else(|| format!("{key} is required"))
}

/// What a caller needs from one `sessions` row, plus `needs` so "waiting for what" does not have to be derived by every client.
fn session_row(s: &Value) -> Value {
    let mut o = Map::new();
    for k in ["session_id", "name", "tool", "state", "waiting_for", "running", "branch", "cwd", "mtime", "last_user_msg", "has_tab", "context_pct", "context_tokens"] {
        if let Some(v) = s.get(k) {
            o.insert(k.to_string(), v.clone());
        }
    }
    let needs = match (s.get("state").and_then(Value::as_str), s.get("waiting_for").and_then(Value::as_str)) {
        (Some("waiting"), Some("user")) => json!("answer"),
        (Some("waiting"), _) => json!("approval"),
        _ => Value::Null,
    };
    o.insert("needs".into(), needs);
    Value::Object(o)
}

fn find_session(link: &dyn Link, id: &str) -> Result<Value, String> {
    let reply = ask(link, json!({"op": "sessions", "limit": 200}))?;
    reply
        .get("sessions")
        .and_then(Value::as_array)
        .and_then(|l| l.iter().find(|s| s.get("session_id").and_then(Value::as_str) == Some(id)))
        .cloned()
        .ok_or_else(|| "session not found".to_string())
}

fn call_tool(link: &dyn Link, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "list_sessions" => {
            let limit = args.get("limit").and_then(Value::as_u64).map_or(50, |n| n.clamp(1, 200));
            let running_only = args.get("running_only").and_then(Value::as_bool).unwrap_or(false);
            let reply = ask(link, json!({"op": "sessions", "limit": limit}))?;
            let mut rows: Vec<Value> = reply
                .get("sessions")
                .and_then(Value::as_array)
                .map(|l| l.iter().filter(|s| !running_only || s.get("running").and_then(Value::as_bool) == Some(true)).map(session_row).collect())
                .unwrap_or_default();
            for r in &mut rows {
                r["archived"] = json!(false);
            }
            if args.get("include_archived").and_then(Value::as_bool).unwrap_or(false) && !running_only {
                let a = ask(link, json!({"op": "sessions", "limit": limit, "archived": true}))?;
                for s in a.get("sessions").and_then(Value::as_array).into_iter().flatten() {
                    let mut r = session_row(s);
                    r["archived"] = json!(true);
                    rows.push(r);
                }
            }
            Ok(json!({"sessions": rows}).to_string())
        }
        "get_session" => {
            let id = str_arg(args, "session_id")?;
            let tail = args.get("tail").and_then(Value::as_u64).map_or(20, |n| n.clamp(1, 100));
            let row = session_row(&find_session(link, id)?);
            let t = ask(link, json!({"op": "transcript", "session_id": id, "tail": tail}))?;
            let mut items = t.get("items").and_then(Value::as_array).cloned().unwrap_or_default();
            let total = t.get("total").cloned().unwrap_or(Value::Null);
            loop {
                let out = json!({"session": row, "total": total, "items": items}).to_string();
                if out.len() <= MAX_REPLY || items.len() <= 1 {
                    return Ok(out);
                }
                // Too big: the newest items matter most, so the oldest go first
                items.remove(0);
            }
        }
        "rename_session" => {
            let id = str_arg(args, "session_id")?;
            let name = str_arg(args, "name")?.trim();
            if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
                return Err(format!("name must be one line of 1 to {MAX_NAME} characters"));
            }
            let row = find_session(link, id)?;
            if row.get("tool").and_then(Value::as_str) != Some("claude") {
                return Err("only Claude Code sessions can be renamed".into());
            }
            match row.get("state").and_then(Value::as_str) {
                Some("idle") => {}
                Some("ended") => return Err("session ended".into()),
                _ => return Err("the session is busy or waiting; rename it when it is idle".into()),
            }
            ask(link, json!({"op": "input", "session_id": id, "kind": "text", "text": format!("/rename {name}")}))?;
            Ok(json!({"ok": true, "session_id": id, "name": name}).to_string())
        }
        "send_message" => {
            let id = str_arg(args, "session_id")?;
            let text = str_arg(args, "text")?;
            if text.trim().is_empty() || text.chars().count() > MAX_TEXT {
                return Err(format!("text must be 1 to {MAX_TEXT} characters"));
            }
            ask(link, json!({"op": "input", "session_id": id, "kind": "text", "text": text}))?;
            Ok(json!({"ok": true, "session_id": id}).to_string())
        }
        "stop_session" => {
            let id = str_arg(args, "session_id")?;
            let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
            ask(link, json!({"op": "stop", "session_id": id, "force": force}))?;
            Ok(json!({"ok": true, "session_id": id}).to_string())
        }
        "resume_session" => {
            let id = str_arg(args, "session_id")?;
            let mut req = json!({"op": "resume", "session_id": id});
            if let Some(b) = args.get("allow_new_tab").and_then(Value::as_bool) {
                req["allow_new_tab"] = json!(b);
            }
            if let Some(m) = args.get("permission_mode").and_then(Value::as_str) {
                req["permission_mode"] = json!(m);
            }
            let r = ask(link, req)?;
            Ok(json!({"ok": true, "session_id": id, "already_running": r.get("already_running").and_then(Value::as_bool).unwrap_or(false), "action": r.get("action").cloned().unwrap_or(Value::Null)}).to_string())
        }
        "archive_session" | "unarchive_session" | "delete_session" | "restore_deleted_session" => {
            let id = str_arg(args, "session_id")?;
            let op = match name {
                "archive_session" => "archive",
                "unarchive_session" => "unarchive",
                "delete_session" => "delete",
                _ => "undelete",
            };
            ask(link, json!({"op": op, "session_id": id}))?;
            Ok(json!({"ok": true, "session_id": id}).to_string())
        }
        _ => Err(format!("unknown tool: {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    // Why these tests exist: this process is what an outside program talks to. A wrong JSON-RPC shape means the client silently
    // shows no tools; a write tool that skipped the link would bypass the user's second switch. Both are checked against a fake link.

    /// Answers `sessions` / `transcript` from fixed data, records every request, and answers `input` like the real link does.
    struct Fake {
        sessions: Value,
        transcript: Value,
        archived: Value,
        write_enabled: bool,
        down: bool,
        seen: RefCell<Vec<Value>>,
    }

    impl Fake {
        fn new() -> Fake {
            Fake {
                sessions: json!([
                    {"session_id": "s1", "name": "alpha", "tool": "claude", "state": "idle", "waiting_for": "", "running": true, "branch": "main", "cwd": "/a", "mtime": 1, "last_user_msg": "hi", "has_tab": true, "context_pct": 40, "pid": 9},
                    {"session_id": "s2", "name": "beta", "tool": "claude", "state": "waiting", "waiting_for": "permission", "running": true, "branch": "x", "cwd": "/b", "mtime": 2, "last_user_msg": "", "has_tab": true},
                    {"session_id": "s3", "name": "gamma", "tool": "codex", "state": "idle", "waiting_for": "", "running": true, "branch": "", "cwd": "/c", "mtime": 3, "last_user_msg": "", "has_tab": false},
                    {"session_id": "s4", "name": "old", "tool": "claude", "state": "ended", "waiting_for": "", "running": false, "branch": "", "cwd": "/d", "mtime": 4, "last_user_msg": "", "has_tab": false},
                    {"session_id": "s5", "name": "asks", "tool": "claude", "state": "waiting", "waiting_for": "user", "running": true, "branch": "", "cwd": "/e", "mtime": 5, "last_user_msg": "", "has_tab": true},
                ]),
                archived: json!([{"session_id": "a1", "name": "shelved", "tool": "claude", "state": "ended", "waiting_for": "", "running": false, "branch": "", "cwd": "/z", "mtime": 0, "last_user_msg": ""}]),
                transcript: json!({"ok": true, "total": 3, "from": 0, "items": [{"role": "user", "text": "a"}, {"role": "assistant", "text": "b"}, {"role": "assistant", "text": "c"}]}),
                write_enabled: true,
                down: false,
                seen: RefCell::new(vec![]),
            }
        }
        fn ops(&self) -> Vec<String> {
            self.seen.borrow().iter().map(|r| r["op"].as_str().unwrap_or("").to_string()).collect()
        }
    }

    impl Link for Fake {
        fn call(&self, req: &Value) -> Result<Value, String> {
            if self.down {
                return Err(NOT_RUNNING.to_string());
            }
            self.seen.borrow_mut().push(req.clone());
            Ok(match req["op"].as_str() {
                Some("sessions") if req["archived"] == true => json!({"ok": true, "sessions": self.archived}),
                Some("sessions") => json!({"ok": true, "sessions": self.sessions}),
                Some("stop" | "resume" | "archive" | "unarchive" | "delete" | "undelete") if !self.write_enabled => json!({"ok": false, "error": "write disabled"}),
                Some("stop") if req["force"] == false && req["session_id"] == "s2" => json!({"ok": false, "error": "session busy", "reason": "needs_force"}),
                Some("delete") if req["session_id"] == "s1" => json!({"ok": false, "error": "session running"}),
                Some("resume") => json!({"ok": true, "action": "opened_new_tab"}),
                Some("stop" | "archive" | "unarchive" | "delete" | "undelete") => json!({"ok": true}),
                Some("transcript") => self.transcript.clone(),
                Some("input") if !self.write_enabled => json!({"ok": false, "error": "write disabled"}),
                Some("input") => json!({"ok": true}),
                _ => json!({"ok": false, "error": "unknown op"}),
            })
        }
    }

    fn rpc(link: &dyn Link, msg: Value) -> Value {
        serde_json::from_str(&handle_message(link, &msg.to_string()).expect("a reply")).unwrap()
    }

    fn call(link: &dyn Link, name: &str, args: Value) -> (bool, Value) {
        let r = rpc(link, json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": args}}));
        let res = &r["result"];
        let text = res["content"][0]["text"].as_str().unwrap_or_default();
        (res["isError"].as_bool().unwrap(), serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
    }

    #[test]
    fn initialize_echoes_the_clients_protocol_and_names_the_server() {
        let l = Fake::new();
        let r = rpc(&l, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}));
        assert_eq!(r["id"], 1);
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "makit");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        let r = rpc(&l, json!({"jsonrpc": "2.0", "id": 2, "method": "initialize", "params": {}}));
        assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSION);
    }

    #[test]
    fn notifications_get_no_reply_and_unknown_methods_get_32601() {
        let l = Fake::new();
        assert!(handle_message(&l, r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
        let r = rpc(&l, json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"}));
        assert_eq!(r["error"]["code"], -32601);
        assert_eq!(rpc(&l, json!({"jsonrpc": "2.0", "id": 4, "method": "ping"}))["result"], json!({}));
        let bad: Value = serde_json::from_str(&handle_message(&l, "{nope").unwrap()).unwrap();
        assert_eq!(bad["error"]["code"], -32700);
        assert_eq!(bad["id"], Value::Null);
    }

    #[test]
    fn tools_list_has_every_tool_and_marks_all_write_ones_destructive() {
        let l = Fake::new();
        let r = rpc(&l, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}));
        let tools = r["result"]["tools"].as_array().unwrap();
        let by = |n: &str| tools.iter().find(|t| t["name"] == n).unwrap_or_else(|| panic!("missing tool {n}")).clone();
        assert_eq!(tools.len(), 10);
        for n in ["list_sessions", "get_session"] {
            assert_eq!(by(n)["annotations"]["readOnlyHint"], true, "{n}");
            assert_eq!(by(n)["annotations"]["destructiveHint"], false, "{n}");
        }
        // Everything that changes something is marked so, because the client's approval card keys off it
        for n in ["rename_session", "send_message", "stop_session", "resume_session", "archive_session", "unarchive_session", "delete_session", "restore_deleted_session"] {
            assert_eq!(by(n)["annotations"]["readOnlyHint"], false, "{n}");
            assert_eq!(by(n)["annotations"]["destructiveHint"], true, "{n}");
        }
        assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
        assert!(tools.iter().all(|t| t["inputSchema"]["required"].as_array().map_or(true, |r| r.iter().all(|k| t["inputSchema"]["properties"].get(k.as_str().unwrap()).is_some()))), "every required key is a declared property");
    }

    #[test]
    fn unknown_tool_is_an_rpc_error() {
        let l = Fake::new();
        let r = rpc(&l, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "release", "arguments": {}}}));
        assert_eq!(r["error"]["code"], -32602);
    }

    #[test]
    fn list_sessions_trims_rows_and_says_what_a_waiting_session_needs() {
        let l = Fake::new();
        let (err, v) = call(&l, "list_sessions", json!({}));
        assert!(!err);
        let rows = v["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert!(rows[0].get("pid").is_none(), "internal fields stay out");
        assert_eq!(rows[0]["context_pct"], 40);
        let need = |id: &str| rows.iter().find(|r| r["session_id"] == id).unwrap()["needs"].clone();
        assert_eq!(need("s1"), Value::Null);
        assert_eq!(need("s2"), "approval");
        assert_eq!(need("s5"), "answer");
        let (_, v) = call(&l, "list_sessions", json!({"running_only": true}));
        assert_eq!(v["sessions"].as_array().unwrap().len(), 4, "the ended one is left out");
    }

    #[test]
    fn list_sessions_clamps_the_limit_it_asks_the_link_for() {
        let l = Fake::new();
        call(&l, "list_sessions", json!({"limit": 100000}));
        call(&l, "list_sessions", json!({"limit": 0}));
        let limits: Vec<u64> = l.seen.borrow().iter().map(|r| r["limit"].as_u64().unwrap()).collect();
        assert_eq!(limits, vec![200, 1]);
    }

    #[test]
    fn get_session_returns_the_row_and_the_transcript_tail() {
        let l = Fake::new();
        let (err, v) = call(&l, "get_session", json!({"session_id": "s1", "tail": 2}));
        assert!(!err);
        assert_eq!(v["session"]["name"], "alpha");
        assert_eq!(v["items"].as_array().unwrap().len(), 3, "the fake link ignores the tail; the request carried it");
        let t = l.seen.borrow().iter().find(|r| r["op"] == "transcript").cloned().unwrap();
        assert_eq!((t["session_id"].as_str(), t["tail"].as_u64()), (Some("s1"), Some(2)));
        let (err, v) = call(&l, "get_session", json!({"session_id": "nope"}));
        assert!(err);
        assert_eq!(v, "session not found");
        let (err, _) = call(&l, "get_session", json!({}));
        assert!(err, "session_id is required");
    }

    #[test]
    fn get_session_drops_the_oldest_items_when_the_answer_is_too_big() {
        let mut l = Fake::new();
        let big = "x".repeat(20_000);
        l.transcript = json!({"ok": true, "total": 4, "from": 0, "items": [
            {"n": 1, "text": big}, {"n": 2, "text": big}, {"n": 3, "text": big}, {"n": 4, "text": big}]});
        let (err, v) = call(&l, "get_session", json!({"session_id": "s1"}));
        assert!(!err);
        let items = v["items"].as_array().unwrap();
        assert!(!items.is_empty() && items.len() < 4);
        assert_eq!(items.last().unwrap()["n"], 4, "the newest item is kept");
    }

    #[test]
    fn send_message_goes_through_the_links_input_op_and_honours_its_switch() {
        let mut l = Fake::new();
        let (err, _) = call(&l, "send_message", json!({"session_id": "s1", "text": "继续"}));
        assert!(!err);
        let sent = l.seen.borrow().iter().find(|r| r["op"] == "input").cloned().unwrap();
        assert_eq!((sent["kind"].as_str(), sent["text"].as_str(), sent["session_id"].as_str()), (Some("text"), Some("继续"), Some("s1")));

        // Second switch off: the link says "write disabled"; the tool must report it, not pretend
        l.write_enabled = false;
        let (err, v) = call(&l, "send_message", json!({"session_id": "s1", "text": "hi"}));
        assert!(err);
        assert_eq!(v, WRITE_OFF);
    }

    #[test]
    fn send_message_checks_its_arguments_before_asking_the_link() {
        let l = Fake::new();
        assert!(call(&l, "send_message", json!({"session_id": "s1", "text": "   "})).0);
        assert!(call(&l, "send_message", json!({"session_id": "s1", "text": "y".repeat(MAX_TEXT + 1)})).0);
        assert!(call(&l, "send_message", json!({"text": "hi"})).0);
        assert!(l.ops().is_empty(), "nothing reached the link");
    }

    #[test]
    fn rename_sends_the_slash_command_to_an_idle_claude_session() {
        let l = Fake::new();
        let (err, v) = call(&l, "rename_session", json!({"session_id": "s1", "name": "  新名字  "}));
        assert!(!err, "{v}");
        let sent = l.seen.borrow().iter().find(|r| r["op"] == "input").cloned().unwrap();
        assert_eq!(sent["text"], "/rename 新名字");
        assert_eq!(sent["kind"], "text");
    }

    #[test]
    fn rename_refuses_what_it_cannot_do_without_writing_anything() {
        let l = Fake::new();
        // busy / waiting, ended, codex, unknown, and bad names
        for (id, name) in [("s2", "x"), ("s5", "x"), ("s4", "x"), ("s3", "x"), ("zzz", "x"), ("s1", "line\nbreak"), ("s1", " "), ("s1", &"n".repeat(MAX_NAME + 1))] {
            let (err, _) = call(&l, "rename_session", json!({"session_id": id, "name": name}));
            assert!(err, "{id} / {name:?} must be refused");
        }
        assert!(!l.ops().contains(&"input".to_string()), "no input op may have been sent");
    }

    #[test]
    fn a_link_that_is_not_there_is_reported_as_a_tool_error_not_a_crash() {
        let mut l = Fake::new();
        l.down = true;
        for (name, args) in [("list_sessions", json!({})), ("get_session", json!({"session_id": "s1"})), ("send_message", json!({"session_id": "s1", "text": "x"})), ("rename_session", json!({"session_id": "s1", "name": "x"}))] {
            let (err, v) = call(&l, name, args);
            assert!(err, "{name}");
            assert_eq!(v, NOT_RUNNING, "{name}");
        }
    }

    #[test]
    fn serve_answers_line_by_line_and_skips_blank_lines_and_notifications() {
        let l = Fake::new();
        let input = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n";
        let mut out = Vec::new();
        serve(&l, input.as_bytes(), &mut out).unwrap();
        let lines: Vec<&str> = std::str::from_utf8(&out).unwrap().lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(serde_json::from_str::<Value>(lines[1]).unwrap()["id"], 2);
    }

    #[test]
    fn each_session_action_becomes_exactly_one_link_op() {
        let l = Fake::new();
        for (tool, op) in [("stop_session", "stop"), ("archive_session", "archive"), ("unarchive_session", "unarchive"), ("delete_session", "delete"), ("restore_deleted_session", "undelete")] {
            l.seen.borrow_mut().clear();
            let (err, _) = call(&l, tool, json!({"session_id": "s3"}));
            assert!(!err, "{tool}");
            assert_eq!(l.ops(), vec![op.to_string()], "{tool}");
            assert_eq!(l.seen.borrow()[0]["session_id"], "s3", "{tool}");
        }
        l.seen.borrow_mut().clear();
        let (err, v) = call(&l, "resume_session", json!({"session_id": "s4", "allow_new_tab": false, "permission_mode": "plan"}));
        assert!(!err);
        assert_eq!(v["action"], "opened_new_tab");
        let sent = l.seen.borrow()[0].clone();
        assert_eq!((sent["op"].as_str(), sent["allow_new_tab"].as_bool(), sent["permission_mode"].as_str()), (Some("resume"), Some(false), Some("plan")));
    }

    #[test]
    fn stop_defaults_to_the_safe_refusal_and_explains_force() {
        let l = Fake::new();
        let (err, v) = call(&l, "stop_session", json!({"session_id": "s2"}));
        assert!(err);
        assert!(v.as_str().unwrap().contains("force: true"), "{v}");
        assert_eq!(l.seen.borrow()[0]["force"], false, "force is sent explicitly, never left to a default somewhere else");
        let (err, _) = call(&l, "stop_session", json!({"session_id": "s2", "force": true}));
        assert!(!err);
    }

    #[test]
    fn delete_of_a_running_session_is_refused_by_the_link_and_reported() {
        let l = Fake::new();
        let (err, v) = call(&l, "delete_session", json!({"session_id": "s1"}));
        assert!(err);
        assert_eq!(v, "session running");
    }

    #[test]
    fn every_write_tool_reports_the_closed_write_switch_and_reads_still_work() {
        let mut l = Fake::new();
        l.write_enabled = false;
        for tool in ["stop_session", "resume_session", "archive_session", "unarchive_session", "delete_session", "restore_deleted_session", "send_message"] {
            let (err, v) = call(&l, tool, json!({"session_id": "s3", "text": "x"}));
            assert!(err, "{tool}");
            assert_eq!(v, WRITE_OFF, "{tool}");
        }
        assert!(!call(&l, "list_sessions", json!({})).0);
        assert!(!call(&l, "get_session", json!({"session_id": "s1"})).0);
    }

    #[test]
    fn write_tools_need_a_session_id() {
        let l = Fake::new();
        for tool in ["stop_session", "resume_session", "archive_session", "unarchive_session", "delete_session", "restore_deleted_session"] {
            assert!(call(&l, tool, json!({})).0, "{tool}");
        }
        assert!(l.ops().is_empty());
    }

    #[test]
    fn archived_sessions_are_listed_only_when_asked_for_and_marked() {
        let l = Fake::new();
        let (_, v) = call(&l, "list_sessions", json!({}));
        let rows = v["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|r| r["archived"] == false));
        let (_, v) = call(&l, "list_sessions", json!({"include_archived": true}));
        let rows = v["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 6);
        assert_eq!((rows[5]["session_id"].as_str(), rows[5]["archived"].as_bool()), (Some("a1"), Some(true)));
    }

    #[cfg(unix)]
    #[test]
    fn socket_link_frames_one_request_and_reads_one_reply() {
        // The wire framing SocketLink uses (one JSON line in, half-close, one line back), against a one-shot listener.
        use std::io::{Read, Write};
        use std::os::unix::net::UnixListener;
        let dir = std::env::temp_dir().join(format!("mk-mcp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("link.sock");
        let listener = UnixListener::bind(&sock).unwrap();
        let t = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = String::new();
            s.read_to_string(&mut buf).unwrap();
            s.write_all(b"{\"ok\":true,\"echo\":1}\n").unwrap();
            buf
        });
        let r = SocketLink(Some(sock.clone())).call(&json!({"op": "hello"}));
        let got = t.join().unwrap();
        assert_eq!(r.unwrap()["echo"], 1);
        assert_eq!(serde_json::from_str::<Value>(got.trim()).unwrap()["op"], "hello");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
