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

pub mod dispatch;
pub mod parse;

wasmtime::component::bindgen!({
    path: "../../wit/shell.wit",
    world: "shell-module",
});

/// The WIT `command-output` record, re-exported so callers do not need to
/// know the generated module path.
pub use crate::exports::local::shell::command::CommandOutput;
pub use dispatch::{Registry, ShellError};

/// Create the Wasmtime engine the shell runs modules in.
///
/// The component model is required for every module, so it is enabled once,
/// here, instead of at each call site.
pub fn engine() -> Result<Engine> {
    let mut config = wasmtime::Config::new();
    config.wasm_component_model(true);
    Engine::new(&config).map_err(|err| anyhow::anyhow!("creating wasmtime engine: {err}"))
}

/// Per-invocation store state. Today it is empty; cwd, env, stdin and the
/// host-provided capabilities will live here.
#[derive(Default)]
pub struct ShellState {}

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
    /// `argv` is the full argument vector; `argv[0]` is the program name.
    pub fn exec(&self, engine: &Engine, argv: &[String]) -> Result<CommandOutput> {
        let linker = Linker::<ShellState>::new(engine);
        let mut store = Store::new(engine, ShellState::default());
        let bindings = ShellModule::instantiate(&mut store, &self.component, &linker)
            .map_err(|err| anyhow::anyhow!("instantiating {}: {err}", self.path.display()))?;

        let result = bindings
            .local_shell_command()
            .call_exec(&mut store, argv)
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
/// it with `[program_name, args...]`, and return its output.
pub fn run(engine: &Engine, component: impl AsRef<Path>, args: &[String]) -> Result<CommandOutput> {
    let path = component.as_ref();
    let mut argv = Vec::with_capacity(args.len() + 1);
    argv.push(program_name(path));
    argv.extend(args.iter().cloned());
    Module::load(engine, path)?.exec(engine, &argv)
}
