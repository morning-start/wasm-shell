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
pub mod parse;

wasmtime::component::bindgen!({
    path: "../../wit",
    world: "shell-module",
});

/// The WIT `command-output` record, re-exported so callers do not need to
/// know the generated module path.
pub use crate::exports::local::shell::command::CommandOutput;
pub use dispatch::{Registry, ShellError};

/// What the sandbox grants to one module invocation.
///
/// Phase 1 is deliberately narrow: a single read-only preopen of the session
/// cwd, mounted in the guest as `.`. No env, no network, no writes.
#[derive(Debug, Clone)]
pub struct Sandbox {
    /// Host directory mounted into the guest as `.`.
    pub root: PathBuf,
    pub read_only: bool,
}

impl Sandbox {
    pub fn read_only(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            read_only: true,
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
        Ok(Self {
            root,
            read_only: true,
        })
    }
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
    let perms = if sandbox.read_only {
        FsPerms::ReadOnly
    } else {
        FsPerms::ReadWrite
    };
    builder
        .preopened_dir(&sandbox.root, ".", perms)
        .map_err(|err| anyhow::anyhow!("preopening {}: {err}", sandbox.root.display()))?;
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
