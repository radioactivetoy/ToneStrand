//! `tonestrand --mcp`: the MCP server an LLM app starts. It speaks MCP (JSON-RPC, one message per line) on standard
//! input and output and passes tool calls to the running ToneStrand window over a local channel. It holds no
//! preset, no catalog and no credentials of its own: with ToneStrand closed or the assistant switched off, every call
//! answers with a plain message.

use std::io::{BufRead, Write};

use serde_json::{json, Value};
use tonestrand_core::llmbridge::{channel, protocol};

const PROTOCOL: &str = "2025-06-18";

/// One incoming message: the answer to send, if any (notifications get none). `call` runs a tool call.
pub(super) fn handle(line: &str, call: &dyn Fn(&str, &Value) -> channel::Reply) -> Option<Value> {
    let msg: Value = serde_json::from_str(line).ok()?;
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let ok = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
    let fail = |code: i64, text: &str| json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}});
    // A notification has no id and gets no answer.
    id.as_ref()?;
    Some(match method {
        "initialize" => {
            let asked = msg.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL);
            ok(json!({
                "protocolVersion": asked,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "tonestrand", "version": env!("CARGO_PKG_VERSION")},
                "instructions": protocol::INSTRUCTIONS,
            }))
        }
        "ping" => ok(json!({})),
        "tools/list" => ok(json!({"tools": protocol::tool_schemas()})),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
            let r = call(name, &args);
            ok(json!({"content": [{"type": "text", "text": r.text}], "isError": r.is_error}))
        }
        other => fail(-32601, &format!("method not found: {other}")),
    })
}

pub(super) fn mcp_tool(_args: &[String], _at: usize) {
    let dir = channel::config_dir();
    let call = |tool: &str, args: &Value| match &dir {
        Some(d) => channel::call(d, tool, args).unwrap_or_else(channel::Reply::err),
        None => channel::Reply::err(channel::NOT_RUNNING),
    };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = handle(&line, &call) {
            if writeln!(out, "{answer}").and_then(|()| out.flush()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(tool: &str, _: &Value) -> channel::Reply {
        channel::Reply::ok(format!("called {tool}"))
    }

    #[test]
    fn initialize_carries_the_instructions_and_asks_for_research() {
        let a = handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#, &fake).unwrap();
        assert_eq!(a["result"]["protocolVersion"], "2025-03-26");
        assert!(a["result"]["instructions"].as_str().unwrap().contains("web search"));
        assert_eq!(a["id"], 1);
    }

    #[test]
    fn tools_list_is_the_closed_list() {
        let a = handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &fake).unwrap();
        let names: Vec<&str> = a["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"edit_preset") && names.contains(&"search_effects"));
        assert!(!names.iter().any(|n| n.contains("raw") || n.contains("slot_write") || n.contains("token")));
    }

    #[test]
    fn a_tool_call_is_passed_on_and_its_answer_returned() {
        let a = handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_rig","arguments":{}}}"#, &fake).unwrap();
        assert_eq!(a["result"]["content"][0]["text"], "called get_rig");
        assert_eq!(a["result"]["isError"], false);
    }

    #[test]
    fn notifications_get_no_answer_and_unknown_methods_an_error() {
        assert!(handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, &fake).is_none());
        let a = handle(r#"{"jsonrpc":"2.0","id":4,"method":"resources/list"}"#, &fake).unwrap();
        assert_eq!(a["error"]["code"], -32601);
    }
}
