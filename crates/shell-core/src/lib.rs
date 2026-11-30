//! Host core for the Wasm shell.
//!
//! This crate owns the single source of truth for the host <-> module
//! contract: the WIT world in `../../wit/shell.wit`. Bindings are generated
//! at compile time by wasmtime's `bindgen!` macro, so a change to the WIT
//! file breaks the host build immediately instead of at runtime.

use std::path::{Path, PathBuf};

use anyhow::Result;
use wasmtime::component::{Component, Linker};
use wasmtime::{Engine, Store};
use wasmtime_wasi::{FsPerms, ResourceTable, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

pub mod dispatch;
pub mod expand;
pub mod parse;

wasmtime::component::bindgen!({
    path: "../../wit",
    world: "shell-module",
});

/// The WIT `command-output` record, re-exported so callers do not need to
/// know the generated module path.
pub use crate::exports::local::shell::command::CommandOutput;
pub use dispatch::{Registry, Session, ShellError};
pub use expand::Vars;

/// What the sandbox grants to one module invocation.
///
/// Phase 1 is deliberately narrow: a single read-only preopen of the session
/// cwd, mounted in the guest as `.`. No env, no network, no writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
}

/// One host directory exposed to the guest at a guest path.
#[derive(Debug, Clone)]
pub struct Mount {
    /// Canonical host directory.
    pub host: PathBuf,
    /// Guest path: "." for the session root, otherwise an absolute POSIX path
    /// such as "/data".
    pub guest: String,
    pub access: Access,
}

/// What the sandbox grants to one module invocation.
#[derive(Debug, Clone)]
pub struct Sandbox {
    pub mounts: Vec<Mount>,
}

impl Sandbox {
    pub fn read_only(root: impl Into<PathBuf>) -> Self {
        Self {
            mounts: vec![Mount {
                host: root.into(),
                guest: ".".to_string(),
                access: Access::ReadOnly,
            }],
        }
    }

    /// Canonicalize the root and require it to be an existing directory.
    pub fn validated(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into();
        let root = root
            .canonicalize()
            .map_err(|err| anyhow::anyhow!("sandbox root {}: {err}", root.display()))?;
        if !root.is_dir() {
            anyhow::bail!("sandbox root {} is not a directory", root.display());
        }
        Ok(Self::read_only(root))
    }

    /// Build a sandbox from mounts, canonicalizing hosts and validating guest
    /// paths. The "." mount must exist and guest paths must not overlap.
    pub fn new(mounts: Vec<Mount>) -> Result<Self> {
        if mounts.is_empty() {
            anyhow::bail!("sandbox needs at least one mount");
        }

        let mut seen = std::collections::BTreeSet::new();
        let mut validated = Vec::with_capacity(mounts.len());

        for mount in mounts {
            let host = mount
                .host
                .canonicalize()
                .map_err(|err| anyhow::anyhow!("mount {}: {err}", mount.host.display()))?;
            if !host.is_dir() {
                anyhow::bail!("mount {} is not a directory", host.display());
            }

            let guest = mount.guest.trim_end_matches('/').to_string();
            let guest = if guest.is_empty() {
                "/".to_string()
            } else {
                guest
            };
            if guest != "."
                && (!guest.starts_with('/')
                    || guest.contains("..")
                    || guest.contains('\\')
                    || guest.contains("//"))
            {
                anyhow::bail!("invalid guest path: {guest}");
            }
            if !seen.insert(guest.clone()) {
                anyhow::bail!("duplicate guest path: {guest}");
            }

            validated.push(Mount {
                host,
                guest,
                access: mount.access,
            });
        }

        if !validated.iter().any(|mount| mount.guest == ".") {
            anyhow::bail!("sandbox needs a \".\" (cwd) mount");
        }

        // Reject overlapping mounts: /data and /data/sub must not coexist.
        for (index, left) in validated.iter().enumerate() {
            for right in validated.iter().skip(index + 1) {
                if overlaps(&left.guest, &right.guest) {
                    anyhow::bail!(
                        "overlapping guest mounts: {} and {}",
                        left.guest,
                        right.guest
                    );
                }
            }
        }

        Ok(Self { mounts: validated })
    }

    pub fn cwd_mount(&self) -> &Mount {
        self.mounts
            .iter()
            .find(|mount| mount.guest == ".")
            .expect("sandbox always has a cwd mount")
    }

    fn mount_for(&self, guest_path: &str) -> Result<&Mount> {
        if guest_path.starts_with('/') {
            let mut best: Option<&Mount> = None;
            for mount in &self.mounts {
                if mount.guest == "." {
                    continue;
                }
                let matches = mount.guest == "/"
                    || guest_path == mount.guest
                    || guest_path.starts_with(&format!("{}/", mount.guest));
                if matches && best.is_none_or(|current| mount.guest.len() > current.guest.len()) {
                    best = Some(mount);
                }
            }
            best.ok_or_else(|| {
                anyhow::anyhow!("path is not under any allowed directory: {guest_path}")
            })
        } else {
            Ok(self.cwd_mount())
        }
    }

    /// Resolve a guest path to a host path, enforcing mount permissions.
    pub fn resolve_host(&self, guest_path: &str, need_write: bool) -> Result<PathBuf> {
        let mount = self.mount_for(guest_path)?;
        if need_write && mount.access != Access::ReadWrite {
            anyhow::bail!("permission denied: {} (mount is read-only)", guest_path);
        }

        let relative = if mount.guest == "." {
            guest_path
        } else if guest_path == mount.guest {
            "."
        } else if mount.guest == "/" {
            guest_path.trim_start_matches('/')
        } else {
            guest_path
                .strip_prefix(&format!("{}/", mount.guest))
                .unwrap_or(guest_path)
        };
        let relative = if relative.is_empty() { "." } else { relative };

        let root = &mount.host;
        let candidate = root.join(relative);
        let resolved = if candidate.exists() {
            candidate
                .canonicalize()
                .map_err(|err| anyhow::anyhow!("{}: {err}", guest_path))?
        } else {
            if !need_write {
                anyhow::bail!("{}: no such file or directory", guest_path);
            }
            let parent = candidate
                .parent()
                .ok_or_else(|| anyhow::anyhow!("{}: invalid path", guest_path))?;
            let name = candidate
                .file_name()
                .ok_or_else(|| anyhow::anyhow!("{}: invalid path", guest_path))?;
            let parent = parent
                .canonicalize()
                .map_err(|err| anyhow::anyhow!("{}: {err}", guest_path))?;
            parent.join(name)
        };

        if !resolved.starts_with(root) {
            anyhow::bail!("permission denied: {} escapes the sandbox", guest_path);
        }
        Ok(resolved)
    }
}

fn overlaps(left: &str, right: &str) -> bool {
    if left == "/" || right == "/" {
        // "/" shadows every other absolute mount; "." only serves relative
        // paths, so "/" and "." can coexist.
        return left != "." && right != ".";
    }
    if left == "." || right == "." {
        return false;
    }
    left == right
        || left.starts_with(&format!("{right}/"))
        || right.starts_with(&format!("{left}/"))
}

/// Create the Wasmtime engine the shell runs modules in.
pub fn engine() -> Result<Engine> {
    let mut config = wasmtime::Config::new();
    config.wasm_component_model(true);
    Engine::new(&config).map_err(|err| anyhow::anyhow!("creating wasmtime engine: {err}"))
}

/// Per-invocation store state: WASI context (preopens, stdio, clocks) plus
/// the resource table WASI uses for guest-owned handles.
pub struct ShellState {
    ctx: WasiCtx,
    table: ResourceTable,
}

impl WasiView for ShellState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

fn wasi_ctx(sandbox: &Sandbox) -> Result<WasiCtx> {
    let mut builder = WasiCtxBuilder::new();
    for mount in &sandbox.mounts {
        let perms = match mount.access {
            Access::ReadOnly => FsPerms::ReadOnly,
            Access::ReadWrite => FsPerms::ReadWrite,
        };
        builder
            .preopened_dir(&mount.host, &mount.guest, perms)
            .map_err(|err| anyhow::anyhow!("preopening {}: {err}", mount.host.display()))?;
    }
    Ok(builder.build())
}

fn wasi_linker(engine: &Engine) -> Result<Linker<ShellState>> {
    let mut linker = Linker::<ShellState>::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
        .map_err(|err| anyhow::anyhow!("adding WASI to the linker: {err}"))?;
    Ok(linker)
}

/// A loaded command module.
pub struct Module {
    component: Component,
    path: PathBuf,
}

impl Module {
    /// Load and validate a WebAssembly component against the `shell-module` world.
    pub fn load(engine: &Engine, path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let component = Component::from_file(engine, path)
            .map_err(|err| anyhow::anyhow!("loading component {}: {err}", path.display()))?;
        Ok(Self {
            component,
            path: path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Instantiate the module in a fresh store and call `exec`.
    ///
    /// `argv` is the full argument vector (`argv[0]` = program name);
    /// `stdin` is the upstream pipeline data; `sandbox` decides what the
    /// module can reach.
    pub fn exec(
        &self,
        engine: &Engine,
        argv: &[String],
        stdin: &[u8],
        sandbox: &Sandbox,
    ) -> Result<CommandOutput> {
        let linker = wasi_linker(engine)?;
        let mut store = Store::new(
            engine,
            ShellState {
                ctx: wasi_ctx(sandbox)?,
                table: ResourceTable::new(),
            },
        );
        let bindings = ShellModule::instantiate(&mut store, &self.component, &linker)
            .map_err(|err| anyhow::anyhow!("instantiating {}: {err}", self.path.display()))?;

        let result = bindings
            .local_shell_command()
            .call_exec(&mut store, argv, stdin)
            .map_err(|err| anyhow::anyhow!("calling command.exec: {err}"))?;

        result.map_err(|err| anyhow::anyhow!("module returned an error: {err}"))
    }
}

/// Program name for a component path: `cat.component.wasm` -> `cat`.
pub fn program_name(component: &Path) -> String {
    let stem = component
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    stem.strip_suffix(".component.wasm")
        .or_else(|| stem.strip_suffix(".wasm"))
        .unwrap_or(&stem)
        .to_string()
}

/// Convenience used by the CLI and integration tests: load `component`, call
/// it with `[program_name, args...]`, `stdin` and `sandbox`.
pub fn run(
    engine: &Engine,
    component: impl AsRef<Path>,
    args: &[String],
    stdin: &[u8],
    sandbox: &Sandbox,
) -> Result<CommandOutput> {
    let path = component.as_ref();
    let mut argv = Vec::with_capacity(args.len() + 1);
    argv.push(program_name(path));
    argv.extend(args.iter().cloned());
    Module::load(engine, path)?.exec(engine, &argv, stdin, sandbox)
}
