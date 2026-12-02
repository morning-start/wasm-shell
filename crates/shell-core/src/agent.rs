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
    /// `sha256:<hex>` of the component this sidecar belongs to. When present
    /// the loader refuses a component whose bytes do not match.
    pub digest: Option<String>,
}

/// Name of the custom section a component may carry its declaration in.
pub const CAPABILITIES_SECTION: &str = "wasm-shell:capabilities";

/// Find a custom section in a wasm binary and return its payload.
///
/// Hand-rolled because the wasm binary format is simple and a parser crate
/// would be a whole dependency for forty lines. Only top-level sections are
/// walked: custom sections are never nested.
fn custom_section(data: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let mut pos = 0usize;
    // Magic + version.
    if data.len() < 8 || &data[0..4] != b"\0asm" {
        return None;
    }
    pos += 8;
    while pos < data.len() {
        let id = data[pos];
        pos += 1;
        let size = read_uleb(data, &mut pos)? as usize;
        let end = pos.checked_add(size)?;
        if end > data.len() {
            return None;
        }
        if id == 0 {
            // Custom section: a name followed by an opaque payload.
            let mut name_pos = pos;
            let name_len = read_uleb(data, &mut name_pos)? as usize;
            let name_end = name_pos.checked_add(name_len)?;
            if name_end <= end {
                if let Ok(name) = std::str::from_utf8(&data[name_pos..name_end]) {
                    if name == wanted {
                        return Some(data[name_end..end].to_vec());
                    }
                }
            }
        }
        pos = end;
    }
    None
}

/// Unsigned LEB128.
fn read_uleb(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        let byte = *data.get(*pos)?;
        *pos += 1;
        result |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

/// Append a capabilities declaration to a component as a custom section.
///
/// Custom sections may appear at any point in a wasm binary, so appending at
/// the end is valid and keeps the rest of the bytes untouched. The file is
/// rewritten in place; callers that need the old copy should keep one.
pub fn embed_capabilities(component: &std::path::Path, json: &str) -> Result<()> {
    // Refuse to embed something that would not parse back.
    Capabilities::parse(json)?;
    let mut bytes = std::fs::read(component)
        .map_err(|err| anyhow::anyhow!("reading {}: {err}", component.display()))?;
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        bail!("{} is not a wasm binary", component.display());
    }
    // Re-embedding replaces the old declaration instead of stacking them.
    if custom_section(&bytes, CAPABILITIES_SECTION).is_some() {
        bytes = strip_custom_section(&bytes, CAPABILITIES_SECTION)?;
    }

    let name = CAPABILITIES_SECTION.as_bytes();
    let payload = json.as_bytes();
    let mut section = Vec::with_capacity(name.len() + payload.len() + 8);
    write_uleb(&mut section, name.len() as u64);
    section.extend_from_slice(name);
    section.extend_from_slice(payload);

    bytes.push(0); // custom section id
    write_uleb(&mut bytes, section.len() as u64);
    bytes.extend_from_slice(&section);

    std::fs::write(component, &bytes)
        .map_err(|err| anyhow::anyhow!("writing {}: {err}", component.display()))?;
    Ok(())
}

/// Drop one custom section, keeping every other byte in place.
fn strip_custom_section(data: &[u8], wanted: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[0..8]);
    let mut pos = 8usize;
    while pos < data.len() {
        let section_start = pos;
        let id = data[pos];
        pos += 1;
        let size = read_uleb(data, &mut pos)
            .ok_or_else(|| anyhow::anyhow!("malformed section length"))?
            as usize;
        let end = pos
            .checked_add(size)
            .ok_or_else(|| anyhow::anyhow!("section length overflow"))?;
        if end > data.len() {
            bail!("truncated section");
        }
        let mut keep = true;
        if id == 0 {
            let mut name_pos = pos;
            let name_len = read_uleb(data, &mut name_pos)
                .ok_or_else(|| anyhow::anyhow!("malformed custom section name"))?
                as usize;
            let name_end = name_pos + name_len;
            if name_end <= end {
                if let Ok(name) = std::str::from_utf8(&data[name_pos..name_end]) {
                    if name == wanted {
                        keep = false;
                    }
                }
            }
        }
        if keep {
            out.extend_from_slice(&data[section_start..end]);
        }
        pos = end;
    }
    Ok(out)
}

fn write_uleb(out: &mut Vec<u8>, mut value: u64) {
    loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            return;
        }
    }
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
                "digest" => caps.digest = Some(string_field(DIGEST_KEY, value)?),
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
        let caps = Self::parse(&text)?;
        caps.verify(component)?;
        Ok(Some(caps))
    }

    /// Refuse a sidecar whose declared digest does not match the component.
    ///
    /// A missing digest is allowed for now (local development); an explicit
    /// one that does not match is always an error, because that is exactly the
    /// swap the field exists to catch.
    pub fn verify(&self, component: &std::path::Path) -> Result<()> {
        let Some(declared) = &self.digest else {
            return Ok(());
        };
        let actual = file_digest(component)?;
        if declared.eq_ignore_ascii_case(&actual) {
            Ok(())
        } else {
            bail!(
                "{}: digest mismatch: capabilities.json declares {declared}, component is {actual}",
                component.display()
            )
        }
    }

    /// Load a declaration from the component itself, if it carries one.
    ///
    /// An embedded declaration is authoritative: it travels with the bytes,
    /// so a swapped sidecar cannot widen what the module asked for. A sidecar
    /// is only consulted when the component has nothing embedded.
    pub fn load_embedded(component: &std::path::Path) -> Result<Option<Self>> {
        let bytes = std::fs::read(component)
            .map_err(|err| anyhow::anyhow!("reading {}: {err}", component.display()))?;
        let Some(payload) = custom_section(&bytes, CAPABILITIES_SECTION) else {
            return Ok(None);
        };
        let text = String::from_utf8(payload)
            .map_err(|_| anyhow::anyhow!("{CAPABILITIES_SECTION} section is not UTF-8"))?;
        let caps = Self::parse(&text)?;
        // An embedded declaration cannot lie about which bytes it belongs to:
        // the digest would have to match the very file it is inside.
        if let Some(declared) = &caps.digest {
            let actual = file_digest(component)?;
            if !declared.eq_ignore_ascii_case(&actual) {
                bail!(
                    "{}: embedded digest {declared} does not match {actual}",
                    component.display()
                );
            }
        }
        Ok(Some(caps))
    }

    /// Prefer the embedded declaration, fall back to the sidecar.
    pub fn load_any(component: &std::path::Path) -> Result<Option<Self>> {
        if let Some(caps) = Self::load_embedded(component)? {
            return Ok(Some(caps));
        }
        Self::load(component)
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

/// Extra sidecar field: the digest the component must have.
const DIGEST_KEY: &str = "digest";

/// Compute the sha256 of a file in the `sha256:<hex>` form OCI uses.
///
/// Kept dependency-free: the digest guards against a swapped artifact, and
/// pulling in a hashing crate for one function is not worth it.
pub fn file_digest(path: &std::path::Path) -> Result<String> {
    let bytes =
        std::fs::read(path).map_err(|err| anyhow::anyhow!("reading {}: {err}", path.display()))?;
    Ok(format!("sha256:{}", sha256_hex(&bytes)))
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 of a byte slice, lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d) = (h[0], h[1], h[2], h[3]);
        let (mut e, mut f, mut g, mut hh) = (h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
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
        // A sidecar that fails to parse or whose digest does not match makes
        // the module unusable as a tool: never silently ignore the mismatch.
        let capabilities = match Capabilities::load_any(&component) {
            Ok(caps) => caps,
            Err(err) => {
                eprintln!("wasm-shell: {err}; {name} is not exposed as an agent tool");
                continue;
            }
        };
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

/// Result of installing one artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub path: std::path::PathBuf,
    pub digest: String,
}

/// Install a component into `modules_dir`, refusing anything that does not
/// match `expected_digest`.
///
/// This is the security-critical half of `wasm-shell install`: fetching is a
/// separate explicit step (OCI needs TLS, which this crate does not carry),
/// but nothing lands in the module directory without a digest match.
pub fn install_component(
    source: &std::path::Path,
    modules_dir: &std::path::Path,
    name: &str,
    expected_digest: &str,
) -> Result<Installed> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        bail!("invalid module name: {name}");
    }
    if !source.is_file() {
        bail!("source is not a file: {}", source.display());
    }

    let digest = file_digest(source)?;
    if !digest.eq_ignore_ascii_case(expected_digest) {
        bail!("digest mismatch: expected {expected_digest}, got {digest}");
    }

    // A digest match on a broken artifact is still a broken artifact.
    let engine = crate::engine()?;
    Module::load(&engine, source)
        .map_err(|err| anyhow::anyhow!("component does not load: {err}"))?;

    let target_dir = modules_dir.join(name);
    std::fs::create_dir_all(&target_dir)
        .map_err(|err| anyhow::anyhow!("creating {}: {err}", target_dir.display()))?;
    let target = target_dir.join(format!("{name}.component.wasm"));
    std::fs::copy(source, &target)
        .map_err(|err| anyhow::anyhow!("copying to {}: {err}", target.display()))?;

    Ok(Installed {
        name: name.to_string(),
        path: target,
        digest,
    })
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
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// Look up an object member; `None` for non-objects and missing keys.
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// The string inside a `Json::String`.
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(text) => Some(text),
            _ => None,
        }
    }

    /// Serialise back to JSON.
    pub(crate) fn to_json(&self) -> String {
        match self {
            Json::Null => "null".to_string(),
            Json::Bool(flag) => flag.to_string(),
            Json::Number(number) => {
                if number.fract() == 0.0 && number.is_finite() {
                    format!("{}", *number as i64)
                } else {
                    number.to_string()
                }
            }
            Json::String(text) => format!("\"{}\"", json_escape(text)),
            Json::Array(items) => {
                let parts: Vec<String> = items.iter().map(Json::to_json).collect();
                format!("[{}]", parts.join(","))
            }
            Json::Object(map) => {
                let parts: Vec<String> = map
                    .iter()
                    .map(|(key, value)| format!("\"{}\":{}", json_escape(key), value.to_json()))
                    .collect();
                format!("{{{}}}", parts.join(","))
            }
        }
    }

    pub(crate) fn parse(text: &str) -> Result<Self, String> {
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
