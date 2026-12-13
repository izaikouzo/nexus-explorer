//! NEXUS: `nexus.exe --mcp`: a Model Context Protocol server over standard input and output, so
//! an AI assistant (Claude Desktop, Claude Code and other MCP clients) can read what Nexus shows
//! and open folders or run commands in it. One JSON-RPC message a line.
//!
//! It only passes requests to the integration API (`api.rs`, the same path as `nexus.exe --api`),
//! so the API's limits hold: nothing that changes files (delete, move, paste, new folder, undo,
//! redo) can be run, and nothing goes over the network. `--mcp --test` runs `nexus_state` and
//! `nexus_commands` once and prints the replies, to check the setup.
//!
//! Replaces `tools/nexus-mcp/nexus-mcp.ps1` (M06), so that Nexus is Rust throughout.

use std::io::{BufRead as _, Write as _};

use serde_json::{Value, json};

/// The command line argument.
pub(crate) const ARG: &str = "--mcp";

/// The protocol version answered when the client names none.
const DEFAULT_PROTOCOL: &str = "2025-06-18";

/// Runs the server until standard input ends, or the test with `--test`.
pub(crate) fn run(args: &[String]) -> std::process::ExitCode {
    crate::bench_index::console::attach();
    rust_i18n::set_locale(&crate::win::ui_locale());
    if args.iter().any(|a| a == "--test") {
        let mut out = std::io::stdout().lock();
        for name in ["nexus_state", "nexus_commands"] {
            let (text, _) = call_tool(name, &Value::Null, &crate::api_cli_reply);
            let _ = writeln!(out, "{name} -> {text}");
        }
        return std::process::ExitCode::SUCCESS;
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if let Some(reply) = handle(&line, &crate::api_cli_reply) {
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
        }
    }
    std::process::ExitCode::SUCCESS
}

/// The tools offered, as `tools/list` gives them.
fn tools() -> Value {
    json!([
        {
            "name": "nexus_state",
            "description": "What Nexus shows: its windows (front to back), their tabs and panes, the folder or page each pane shows, and (with selection) the selected items as full paths.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "selection": { "type": "boolean", "description": "Include the selected items (default false)." }
                }
            }
        },
        {
            "name": "nexus_open",
            "description": "Shows a folder in Nexus's active pane (or a new tab) and brings the window to the front. A file's path opens its folder with the file selected.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Full path: a folder, a drive (D:\\), a share (\\\\server\\share) or a file." },
                    "new_tab": { "type": "boolean", "description": "Open in a new tab (default false)." },
                    "select": { "type": "array", "items": { "type": "string" }, "description": "Names of items in that folder to select." }
                },
                "required": ["path"]
            }
        },
        {
            "name": "nexus_commands",
            "description": "The command ids nexus_run takes, with their names in Nexus's language. Commands that change files are not among them.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "nexus_run",
            "description": "Runs a command (an id from nexus_commands) in Nexus's active pane, as the command palette would.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "A command id from nexus_commands." }
                },
                "required": ["id"]
            }
        }
    ])
}

/// Answers one line from the client; `None` for a notification (no id) or a blank line.
/// `api` sends an integration API request (JSON text) and returns the reply.
fn handle(line: &str, api: &dyn Fn(&str) -> Vec<u8>) -> Option<String> {
    if line.trim().is_empty() {
        return None;
    }
    let Ok(msg) = serde_json::from_str::<Value>(line) else {
        return Some(
            json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "parse error" } })
                .to_string(),
        );
    };
    let id = msg.get("id").cloned();
    let method = msg
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "nexus", "version": crate::build_info::VERSION }
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
            let (text, is_error) = call_tool(name, &arguments, api);
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
        }
        other => {
            // Notifications (no id) need no answer.
            let id = id?;
            return Some(
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("method not found: {other}") }
                })
                .to_string(),
            );
        }
    };
    let id = id?;
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
}

/// Runs a tool: the API request it makes, sent with `api`; returns the reply text and whether it
/// is an error.
fn call_tool(name: &str, args: &Value, api: &dyn Fn(&str) -> Vec<u8>) -> (String, bool) {
    let request = match request_for(name, args) {
        Ok(request) => request,
        Err(message) => return (message, true),
    };
    let reply = api(&request.to_string());
    let error = crate::api::is_error(&reply);
    (String::from_utf8_lossy(&reply).trim().to_string(), error)
}

/// The integration API request for a tool call.
fn request_for(name: &str, args: &Value) -> Result<Value, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
    match name {
        "nexus_state" => Ok(json!({ "v": 1, "cmd": "state", "selection": flag("selection") })),
        "nexus_open" => {
            let path = text("path")
                .filter(|p| !p.is_empty())
                .ok_or("path is required")?;
            let mut request = json!({ "v": 1, "cmd": "open", "path": path });
            if flag("new_tab") {
                request["new_tab"] = json!(true);
            }
            if let Some(select) = args.get("select").and_then(Value::as_array) {
                let names: Vec<&str> = select.iter().filter_map(Value::as_str).collect();
                request["select"] = json!(names);
            }
            Ok(request)
        }
        "nexus_commands" => Ok(json!({ "v": 1, "cmd": "commands" })),
        "nexus_run" => {
            let id = text("id")
                .filter(|i| !i.is_empty())
                .ok_or("id is required")?;
            Ok(json!({ "v": 1, "cmd": "run", "id": id }))
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(line: &str, api: &dyn Fn(&str) -> Vec<u8>) -> Value {
        serde_json::from_str(&handle(line, api).expect("an answer")).unwrap()
    }

    #[test]
    fn the_client_is_greeted_and_offered_the_four_tools() {
        let api = |_: &str| -> Vec<u8> { panic!("no API call") };
        let hello = reply(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
            &api,
        );
        assert_eq!(hello["id"], 1);
        assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(hello["result"]["serverInfo"]["name"], "nexus");
        assert!(
            handle(
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
                &api
            )
            .is_none()
        );
        let list = reply(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &api);
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            ["nexus_state", "nexus_open", "nexus_commands", "nexus_run"]
        );
        let unknown = reply(
            r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#,
            &api,
        );
        assert_eq!(unknown["error"]["code"], -32601);
        let broken = reply("{not json", &api);
        assert_eq!(broken["error"]["code"], -32700);
    }

    #[test]
    fn tool_calls_become_api_requests_and_their_replies() {
        let sent = std::cell::RefCell::new(Vec::new());
        let api = |request: &str| -> Vec<u8> {
            sent.borrow_mut()
                .push(serde_json::from_str::<Value>(request).unwrap());
            br#"{"v":1,"ok":true}"#.to_vec()
        };
        let open = reply(
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"nexus_open","arguments":{"path":"D:\\x","new_tab":true,"select":["a.txt"]}}}"#,
            &api,
        );
        assert_eq!(open["result"]["isError"], false);
        assert_eq!(open["result"]["content"][0]["text"], r#"{"v":1,"ok":true}"#);
        assert_eq!(
            sent.borrow()[0],
            json!({ "v": 1, "cmd": "open", "path": "D:\\x", "new_tab": true, "select": ["a.txt"] })
        );
        let missing = reply(
            r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"nexus_run","arguments":{}}}"#,
            &api,
        );
        assert_eq!(missing["result"]["isError"], true);
        assert_eq!(sent.borrow().len(), 1, "nothing sent without an id");
        let state = reply(
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"nexus_state"}}"#,
            &api,
        );
        assert_eq!(state["result"]["isError"], false);
        assert_eq!(
            sent.borrow()[1],
            json!({ "v": 1, "cmd": "state", "selection": false })
        );
    }
}
