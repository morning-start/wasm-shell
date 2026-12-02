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

/// Load every module in `dir` for agent use, keyed by tool name.
///
/// Only modules that load cleanly are exposed; a broken component simply is
/// not a tool, so an agent cannot be told about something it cannot call.
pub fn load_tools(
    engine: &wasmtime::Engine,
    dir: impl AsRef<std::path::Path>,
) -> Result<BTreeMap<String, Module>> {
    let dir = dir.as_ref();
    let mut tools = BTreeMap::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(tools),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let component = if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            path.join(format!("{name}.component.wasm"))
        } else if path.extension().and_then(|e| e.to_str()) == Some("wasm") {
            path.clone()
        } else {
            continue;
        };
        if !component.is_file() {
            continue;
        }
        let name = crate::program_name(&component);
        if let Ok(module) = Module::load(engine, &component) {
            tools.insert(name, module);
        }
    }
    Ok(tools)
}

/// A module's `capabilities.json`: what it *applies for*. A declaration is a
/// request, never a grant — the host still decides, and only the stricter of
/// (declaration, policy) is granted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub name: String,
    pub version: String,
    /// Guest paths the module applies to read.
    pub read: Vec<String>,
    /// Guest paths the module applies to write.
    pub write: Vec<String>,
    /// Environment variables it applies to read.
    pub env: Vec<String>,
    /// `host:port` pairs it applies to reach.
    pub net: Vec<String>,
    pub clock: bool,
    pub random: bool,
}

impl Capabilities {
    /// Parse the sidecar. Unknown fields are refused so a typo cannot quietly
    /// widen what a module appears to request.
    pub fn parse(json: &str) -> Result<Self> {
        let value = Json::parse(json.trim())
            .map_err(|err| anyhow::anyhow!("invalid capabilities JSON: {err}"))?;
        let Json::Object(map) = value else {
            bail!("capabilities.json must be a JSON object");
        };
        let mut caps = Self::default();
        for (key, value) in map {
            match key.as_str() {
                "name" => caps.name = string_field("name", value)?,
                "version" => caps.version = string_field("version", value)?,
                "permissions" => {
                    let Json::Object(perms) = value else {
                        bail!("permissions must be an object");
                    };
                    for (key, value) in perms {
                        match key.as_str() {
                            "fs" => {
                                let Json::Object(fs) = value else {
                                    bail!("permissions.fs must be an object");
                                };
                                for (key, value) in fs {
                                    match key.as_str() {
                                        "read" => {
                                            caps.read = string_list("permissions.fs.read", value)?
                                        }
                                        "write" => {
                                            caps.write = string_list("permissions.fs.write", value)?
                                        }
                                        other => bail!("unknown permission field: {other}"),
                                    }
                                }
                            }
                            "env" => caps.env = string_list("permissions.env", value)?,
                            "net" => caps.net = string_list("permissions.net", value)?,
                            "clock" => caps.clock = bool_field("permissions.clock", value)?,
                            "random" => caps.random = bool_field("permissions.random", value)?,
                            other => bail!("unknown permission field: {other}"),
                        }
                    }
                }
                other => bail!("unknown capabilities field: {other}"),
            }
        }
        Ok(caps)
    }

    /// Load `capabilities.json` next to a component, if there is one.
    pub fn load(component: &std::path::Path) -> Result<Option<Self>> {
        let sidecar = component.with_file_name("capabilities.json");
        if !sidecar.is_file() {
            return Ok(None);
        }
        let text = std::fs::read_to_string(&sidecar)
            .map_err(|err| anyhow::anyhow!("reading {}: {err}", sidecar.display()))?;
        Self::parse(&text).map(Some)
    }

    /// Narrow a host sandbox to what the module asked for **and** the host
    /// granted. A declaration never adds a mount the host did not offer.
    pub fn narrow(&self, sandbox: &crate::Sandbox) -> crate::Sandbox {
        if self.read.is_empty() && self.write.is_empty() {
            // No filesystem application: the module gets nothing.
            return crate::Sandbox {
                mounts: Vec::new(),
                root_host: sandbox.root_host.clone(),
            };
        }
        let mut mounts = Vec::new();
        for mount in &sandbox.mounts {
            let wants_read = self.read.iter().any(|path| covers(path, &mount.guest));
            let wants_write = self.write.iter().any(|path| covers(path, &mount.guest));
            if !wants_read && !wants_write {
                continue;
            }
            let access = if wants_write && mount.access == crate::Access::ReadWrite {
                crate::Access::ReadWrite
            } else {
                crate::Access::ReadOnly
            };
            mounts.push(crate::Mount {
                host: mount.host.clone(),
                guest: mount.guest.clone(),
                access,
            });
        }
        crate::Sandbox {
            mounts,
            root_host: sandbox.root_host.clone(),
        }
    }
}

/// Does a declared guest path cover the mount at `guest`?
fn covers(declared: &str, guest: &str) -> bool {
    if declared == "*" {
        return true;
    }
    let declared = declared.trim_end_matches('/');
    guest == "."
        || declared == "."
        || guest == declared
        || guest.starts_with(&format!("{declared}/"))
}

fn string_field(name: &str, value: Json) -> Result<String> {
    match value {
        Json::String(text) => Ok(text),
        _ => bail!("{name} must be a string"),
    }
}

fn string_list(name: &str, value: Json) -> Result<Vec<String>> {
    let Json::Array(items) = value else {
        bail!("{name} must be an array of strings");
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Json::String(text) => out.push(text),
            _ => bail!("{name} must be an array of strings"),
        }
    }
    Ok(out)
}

fn bool_field(name: &str, value: Json) -> Result<bool> {
    match value {
        Json::Bool(flag) => Ok(flag),
        _ => bail!("{name} must be a boolean"),
    }
}

/// A loaded tool: the module plus whatever it applied for.
pub struct Tool {
    pub module: Module,
    pub capabilities: Option<Capabilities>,
}

/// Every module in `dir` as a tool, keeping capability sidecars that parse.
pub fn load_tool_set(
    engine: &wasmtime::Engine,
    dir: impl AsRef<std::path::Path>,
) -> Result<BTreeMap<String, Tool>> {
    let dir = dir.as_ref();
    let mut tools = BTreeMap::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(tools),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let component = if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            path.join(format!("{name}.component.wasm"))
        } else if path.extension().and_then(|e| e.to_str()) == Some("wasm") {
            path.clone()
        } else {
            continue;
        };
        if !component.is_file() {
            continue;
        }
        let name = crate::program_name(&component);
        let Ok(module) = Module::load(engine, &component) else {
            continue;
        };
        let capabilities = Capabilities::load(&component).ok().flatten();
        tools.insert(
            name,
            Tool {
                module,
                capabilities,
            },
        );
    }
    Ok(tools)
}

/// The tool catalogue an agent host advertises.
pub fn list_tools(
    engine: &wasmtime::Engine,
    tools: &BTreeMap<String, Module>,
) -> Vec<ToolDescriptor> {
    let _ = engine;
    tools
        .keys()
        .map(|name| ToolDescriptor {
            name: name.clone(),
            description: format!("run the {name} capability module"),
            input_schema: r#"{"type":"object","properties":{"args":{"type":"array","items":{"type":"string"}},"stdin":{"type":"string"}},"additionalProperties":false}"#.to_string(),
        })
        .collect()
}

/// Render one outcome as the JSON an agent host returns to a model.
pub fn outcome_json(outcome: &ToolOutcome) -> String {
    match outcome {
        ToolOutcome::Ok { content_json } => {
            format!("{{\"ok\":true,\"result\":{content_json}}}")
        }
        ToolOutcome::Denied(denial) => format!(
            "{{\"ok\":false,\"denied\":\"{}\"}}",
            json_escape(&denial.to_string())
        ),
        ToolOutcome::Failed(message) => {
            format!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(message))
        }
    }
}

pub(crate) fn json_escape(text: &str) -> String {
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
            retried_outer_quotes: false,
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
    retried_outer_quotes: bool,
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
        // Windows argv quoting strips inner quotes before they reach us, so a
        // blob wrapped in one redundant pair of quotes is retried bare.
        if !self.retried_outer_quotes
            && self.bytes.first() == Some(&b'"')
            && self.bytes.last() == Some(&b'"')
            && self.bytes.len() > 2
        {
            self.retried_outer_quotes = true;
            let inner = &self.bytes[1..self.bytes.len() - 1];
            let retry = Json::parse(std::str::from_utf8(inner).unwrap_or(""));
            if retry.is_ok() {
                self.pos = self.bytes.len();
                return retry;
            }
            self.retried_outer_quotes = true;
        }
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
