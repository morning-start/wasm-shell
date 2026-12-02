//! Minimal MCP (Model Context Protocol) server over stdio.
//!
//! Only the three methods an agent host needs are implemented: `initialize`,
//! `tools/list` and `tools/call`. Everything else is answered with a proper
//! JSON-RPC error instead of being silently ignored, so a client can tell the
//! difference between "not supported" and "broken".
//!
//! Authorisation stays where it was designed to be: an MCP client gets the same
//! `ToolPolicy` the in-process bridge uses, and the default is still deny-all
//! unless the operator approved tools on the command line.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};

use anyhow::Result;

use crate::agent::{self, json_escape, Installed, Json};
use crate::{Module, ToolInput, ToolPolicy};

/// What the server reports about itself during `initialize`.
pub const SERVER_NAME: &str = "wasm-shell";
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// One MCP session: the loaded modules plus the policy that decided which of
/// them the client may actually call.
pub struct Server {
    engine: wasmtime::Engine,
    tools: BTreeMap<String, Module>,
    policy: ToolPolicy,
}

impl Server {
    pub fn new(
        engine: wasmtime::Engine,
        modules_dir: &std::path::Path,
        policy: ToolPolicy,
    ) -> Result<Self> {
        let tools = agent::load_tools(&engine, modules_dir)?;
        Ok(Self {
            engine,
            tools,
            policy,
        })
    }

    /// Read newline-delimited JSON-RPC from `input`, write responses to
    /// `output`, until EOF.
    pub fn serve<R: BufRead, W: Write>(&self, input: R, mut output: W) -> Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            if let Some(response) = self.handle_line(&line) {
                output.write_all(response.as_bytes())?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// Handle one JSON-RPC message. Notifications (no `id`) produce no reply.
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let request = match McpRequest::parse(line) {
            Ok(request) => request,
            Err(err) => return Some(error_response(None, -32700, &err)),
        };
        let Some(id) = request.id.clone() else {
            // A notification such as `notifications/initialized`: no reply.
            return None;
        };
        let reply = match request.method.as_str() {
            "initialize" => Ok(initialize_result()),
            "tools/list" => Ok(self.tools_list_result()),
            "tools/call" => self.tools_call_result(&request.params),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        Some(match reply {
            Ok(result) => format!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{result}}}"),
            Err((code, message)) => error_response(Some(&id), code, &message),
        })
    }

    fn tools_list_result(&self) -> String {
        let entries: Vec<String> = self
            .tools
            .keys()
            .map(|name| {
                format!(
                    "{{\"name\":\"{}\",\"description\":\"run the {name} capability module\",\"inputSchema\":{}}}",
                    name,
                    input_schema()
                )
            })
            .collect();
        format!("{{\"tools\":[{}]}}", entries.join(","))
    }

    fn tools_call_result(&self, params: &Json) -> Result<String, (i64, String)> {
        let name = params
            .get("name")
            .and_then(Json::as_str)
            .ok_or((-32602, "tools/call requires a string `name`".to_string()))?;
        let arguments = params
            .get("arguments")
            .map(Json::to_json)
            .unwrap_or_else(|| "{}".to_string());
        let input = ToolInput::parse(&arguments)
            .map_err(|err| (-32602, format!("invalid arguments: {err}")))?;

        let outcome = agent::call_tool(&self.engine, &self.tools, name, &input, &self.policy);
        let text = agent::outcome_json(&outcome);
        let is_error = !matches!(outcome, agent::ToolOutcome::Ok { .. });
        Ok(format!(
            "{{\"content\":[{{\"type\":\"text\",\"text\":\"{}\"}}],\"isError\":{is_error}}}",
            json_escape(&text)
        ))
    }
}

fn initialize_result() -> String {
    format!(
        "{{\"protocolVersion\":\"{PROTOCOL_VERSION}\",\"capabilities\":{{\"tools\":{{}}}},\"serverInfo\":{{\"name\":\"{SERVER_NAME}\",\"version\":\"{}\"}}}}",
        env!("CARGO_PKG_VERSION")
    )
}

fn input_schema() -> &'static str {
    r#"{"type":"object","properties":{"args":{"type":"array","items":{"type":"string"}},"stdin":{"type":"string"}},"additionalProperties":false}"#
}

fn error_response(id: Option<&str>, code: i64, message: &str) -> String {
    let id = id.unwrap_or("null");
    format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{{\"code\":{code},\"message\":\"{}\"}}}}",
        json_escape(message)
    )
}

/// The parts of a JSON-RPC request this server needs.
struct McpRequest {
    id: Option<String>,
    method: String,
    params: Json,
}

impl McpRequest {
    fn parse(line: &str) -> Result<Self, String> {
        let value = Json::parse(line)?;
        let method = value
            .get("method")
            .and_then(Json::as_str)
            .ok_or("missing method")?
            .to_string();
        let id = match value.get("id") {
            Some(Json::Number(number)) => Some((*number as i64).to_string()),
            Some(Json::String(text)) => Some(format!("\"{}\"", json_escape(text))),
            _ => None,
        };
        let params = value.get("params").cloned().unwrap_or(Json::Null);
        Ok(Self { id, method, params })
    }
}

/// `installed` is unused here but keeps the re-export honest for callers that
/// only need the install path.
#[allow(dead_code)]
fn _installed_marker(_: &Installed) {}
