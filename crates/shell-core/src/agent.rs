//! Agent-side invocation of capability modules.
//!
//! Design (docs/04-contract-agent.md, ADR-0004): modules expose one shell
//! contract; the Agent path reuses that very implementation and only changes
//! **who authorises**. A shell call is authorised because the user typed it; an
//! agent call is denied unless the host decides otherwise, so the default here
//! is refusal and the caller must pass an explicit policy.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{bail, Result};

use crate::{Module, Sandbox};

/// What a tool call is allowed to do. Deny-by-default: every field starts
/// empty/false and only an explicit `allow` turns something on.
#[derive(Debug, Clone, Default)]
pub struct ToolPolicy {
    /// Tool names the host approved for this call. Empty = nothing approved.
    pub allowed_tools: BTreeSet<String>,
    /// Sandbox handed to the module when the call is approved.
    pub sandbox: Option<Sandbox>,
}

impl ToolPolicy {
    /// A policy that approves nothing.
    pub fn deny_all() -> Self {
        Self::default()
    }

    /// Approve one tool name and the sandbox it may run with.
    pub fn allow(mut self, tool: impl Into<String>, sandbox: Sandbox) -> Self {
        self.allowed_tools.insert(tool.into());
        self.sandbox = Some(sandbox);
        self
    }
}

/// One tool as seen by an agent host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDescriptor {
    pub name: String,
    pub description: String,
    /// JSON Schema for `call` input, kept as text so the shape can evolve
    /// without breaking the host build.
    pub input_schema: String,
}

/// Why a tool call did not run. The host returns this instead of an exit code
/// so the model gets a readable, structured reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Denial {
    /// The policy does not list this tool.
    NotApproved(String),
    /// The policy approved the tool but supplied no sandbox.
    NoSandbox(String),
    /// The module does not exist in the registry.
    UnknownTool(String),
}

impl std::fmt::Display for Denial {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Denial::NotApproved(name) => {
                write!(f, "tool {name} is not approved by the host policy")
            }
            Denial::NoSandbox(name) => {
                write!(f, "tool {name} was approved without a sandbox")
            }
            Denial::UnknownTool(name) => write!(f, "tool {name} is not installed"),
        }
    }
}

impl std::error::Error for Denial {}

/// One agent call outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOutcome {
    Ok {
        /// Command output as JSON: `{"stdout":"...","stderr":"...","exitCode":N}`.
        content_json: String,
    },
    Denied(Denial),
    Failed(String),
}

/// Run one tool call through the module that backs it.
///
/// The module is invoked exactly as the shell would invoke it, so both
/// contracts share one implementation; only the authorisation differs.
pub fn call_tool(
    engine: &wasmtime::Engine,
    modules: &BTreeMap<String, Module>,
    name: &str,
    input: &ToolInput,
    policy: &ToolPolicy,
) -> ToolOutcome {
    if !policy.allowed_tools.contains(name) {
        return ToolOutcome::Denied(Denial::NotApproved(name.to_string()));
    }
    let Some(sandbox) = policy.sandbox.clone() else {
        return ToolOutcome::Denied(Denial::NoSandbox(name.to_string()));
    };
    let Some(module) = modules.get(name) else {
        return ToolOutcome::Denied(Denial::UnknownTool(name.to_string()));
    };
    let argv = input.to_argv(name);
    match module.exec(engine, &argv, &input.stdin, &sandbox) {
        Ok(output) => ToolOutcome::Ok {
            content_json: output_to_json(&output),
        },
        Err(err) => ToolOutcome::Failed(err.to_string()),
    }
}

/// The JSON-in half of the contract: agent input is a JSON object.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolInput {
    pub args: Vec<String>,
    pub stdin: Vec<u8>,
}

impl ToolInput {
    /// Parse `{"args": ["a","b"], "stdin": "..."}`. Unknown keys are refused
    /// rather than ignored, so a typo cannot silently change behaviour.
    pub fn parse(json: &str) -> Result<Self> {
        let trimmed = json.trim();
        if trimmed.is_empty() {
            return Ok(Self::default());
        }
        let value: Json = Json::parse(trimmed)
            .map_err(|err| anyhow::anyhow!("invalid tool input JSON: {err}"))?;
        let Json::Object(map) = value else {
            bail!("tool input must be a JSON object");
        };
        let mut input = Self::default();
        for (key, value) in map {
            match key.as_str() {
                "args" => {
                    let Json::Array(items) = value else {
                        bail!("args must be an array of strings");
                    };
                    for item in items {
                        let Json::String(text) = item else {
                            bail!("args must be an array of strings");
                        };
                        input.args.push(text);
                    }
                }
                "stdin" => {
                    let Json::String(text) = value else {
                        bail!("stdin must be a string");
                    };
                    input.stdin = text.into_bytes();
                }
                other => bail!("unknown tool input field: {other}"),
            }
        }
        Ok(input)
    }

    /// argv for the module: program name first, like the shell path.
    pub fn to_argv(&self, name: &str) -> Vec<String> {
        let mut argv = Vec::with_capacity(self.args.len() + 1);
        argv.push(name.to_string());
        argv.extend(self.args.iter().cloned());
        argv
    }
}

fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => out.push(ch),
        }
    }
    out
}

/// `command-output` as JSON. stdout/stderr are lossy-decoded text; binary
/// payloads keep their byte count instead of pretending to be valid UTF-8.
pub fn output_to_json(output: &crate::CommandOutput) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    format!(
        "{{\"stdout\":\"{}\",\"stderr\":\"{}\",\"exitCode\":{}}}",
        json_escape(&stdout),
        json_escape(&stderr),
        output.exit_code
    )
}

/// The smallest JSON reader the tool contract needs: objects, arrays,
/// strings, numbers, booleans and null.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn parse(text: &str) -> Result<Self, String> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            pos: 0,
        };
        let value = parser.value()?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err(format!("trailing data at byte {}", parser.pos));
        }
        Ok(value)
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        match self.bytes.get(self.pos) {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::String(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(_) => self.number(),
            None => Err("unexpected end of input".into()),
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json, String> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(format!("expected {word} at byte {}", self.pos))
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(Json::Object(map));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err(format!("expected ':' at byte {}", self.pos));
            }
            self.pos += 1;
            let value = self.value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(map));
                }
                _ => return Err(format!("expected ',' or '}}' at byte {}", self.pos)),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.pos += 1;
        let mut items = Vec::new();
        self.skip_ws();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("expected ',' or ']' at byte {}", self.pos)),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return Err(format!("expected string at byte {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(&b) = self.bytes.get(self.pos) else {
                return Err("unterminated string".into());
            };
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(&esc) = self.bytes.get(self.pos) else {
                        return Err("unterminated escape".into());
                    };
                    let ch = match esc {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let end = self.pos + 5;
                            let hex = self
                                .bytes
                                .get(self.pos + 1..end)
                                .ok_or("truncated \\u escape")?;
                            let code = u32::from_str_radix(
                                std::str::from_utf8(hex).map_err(|_| "bad hex")?,
                                16,
                            )
                            .map_err(|_| "bad hex")?;
                            self.pos = end - 1;
                            char::from_u32(code).unwrap_or('?')
                        }
                        other => return Err(format!("unknown escape \\{}", other as char)),
                    };
                    out.push(ch);
                    self.pos += 1;
                }
                _ => {
                    let start = self.pos;
                    while let Some(&b) = self.bytes.get(self.pos) {
                        if b == b'"' || b == b'\\' {
                            break;
                        }
                        self.pos += 1;
                    }
                    let chunk = std::str::from_utf8(&self.bytes[start..self.pos])
                        .map_err(|_| "invalid UTF-8 in string")?;
                    out.push_str(chunk);
                }
            }
        }
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| "bad number")?;
        text.parse::<f64>()
            .map(Json::Number)
            .map_err(|_| format!("invalid number at byte {start}"))
    }
}
