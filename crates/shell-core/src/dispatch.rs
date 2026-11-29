//! Module registry and command dispatch.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use wasmtime::Engine;

use crate::parse::{self, ParseError, Pipeline, SimpleCommand};
use crate::{CommandOutput, Module, Sandbox};

/// Errors that map to shell exit codes (see docs/05-compatibility.md).
#[derive(Debug)]
pub enum ShellError {
    Parse(ParseError),
    NotFound(String),
    Module {
        command: String,
        source: anyhow::Error,
    },
}

impl ShellError {
    pub fn exit_code(&self) -> i32 {
        match self {
            ShellError::Parse(_) => 2,
            ShellError::NotFound(_) => 127,
            ShellError::Module { .. } => 70,
        }
    }
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShellError::Parse(err) => write!(f, "{err}"),
            ShellError::NotFound(command) => write!(f, "{command}: command not found"),
            ShellError::Module { command, source } => write!(f, "{command}: {source}"),
        }
    }
}

impl std::error::Error for ShellError {}

impl From<ParseError> for ShellError {
    fn from(err: ParseError) -> Self {
        ShellError::Parse(err)
    }
}

/// Command name -> component path, discovered from a modules directory.
pub struct Registry {
    engine: Engine,
    sandbox: Sandbox,
    entries: BTreeMap<String, PathBuf>,
}

impl Registry {
    /// Scan `dir` for `<name>/<name>.component.wasm` or `<name>.component.wasm`.
    pub fn discover(
        engine: Engine,
        dir: impl AsRef<Path>,
        sandbox: Sandbox,
    ) -> anyhow::Result<Self> {
        let dir = dir.as_ref();
        let mut entries = BTreeMap::new();

        for entry in std::fs::read_dir(dir)
            .map_err(|err| anyhow::anyhow!("reading modules directory {}: {err}", dir.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                let name = match path.file_name().and_then(|n| n.to_str()) {
                    Some(name) => name.to_string(),
                    None => continue,
                };
                let component = path.join(format!("{name}.component.wasm"));
                if component.is_file() {
                    entries.insert(name, component);
                }
            } else if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
                if let Some(name) = file_name.strip_suffix(".component.wasm") {
                    entries.insert(name.to_string(), path.clone());
                }
            }
        }

        Ok(Self {
            engine,
            sandbox,
            entries,
        })
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn sandbox(&self) -> &Sandbox {
        &self.sandbox
    }

    pub fn commands(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn resolve(&self, command: &str) -> Option<&Path> {
        self.entries.get(command).map(PathBuf::as_path)
    }

    /// Execute one simple command with the given stdin.
    pub fn exec(&self, command: &SimpleCommand, stdin: &[u8]) -> Result<CommandOutput, ShellError> {
        let name = command
            .argv
            .first()
            .ok_or(ShellError::Parse(ParseError::Empty))?;
        let path = self
            .resolve(name)
            .ok_or_else(|| ShellError::NotFound(name.clone()))?;

        let module = Module::load(&self.engine, path).map_err(|source| ShellError::Module {
            command: name.clone(),
            source,
        })?;

        module
            .exec(&self.engine, &command.argv, stdin, &self.sandbox)
            .map_err(|source| ShellError::Module {
                command: name.clone(),
                source,
            })
    }

    /// Run one pipeline: feed each command's stdout into the next command's
    /// stdin. stderr is collected in order; the exit code is the last
    /// command's (bash's default, before `pipefail`).
    fn exec_pipeline(
        &self,
        pipeline: &Pipeline,
        stdin: &[u8],
    ) -> Result<CommandOutput, ShellError> {
        let mut input = stdin.to_vec();
        let mut stderr = Vec::new();
        let last = pipeline.commands.len();

        for (index, command) in pipeline.commands.iter().enumerate() {
            let output = self.exec(command, &input)?;
            stderr.extend_from_slice(&output.stderr);
            input = output.stdout;
            if index + 1 == last {
                return Ok(CommandOutput {
                    stdout: input,
                    stderr,
                    exit_code: output.exit_code,
                });
            }
        }

        Ok(CommandOutput {
            stdout: Vec::new(),
            stderr,
            exit_code: 0,
        })
    }

    /// Parse and execute a line: newline-separated pipelines, each getting the
    /// same stdin; output and stderr are concatenated.
    pub fn run_line(&self, line: &str, stdin: &[u8]) -> Result<CommandOutput, ShellError> {
        let pipelines = parse::parse_line(line)?;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_code = 0;

        for pipeline in pipelines {
            let output = self.exec_pipeline(&pipeline, stdin)?;
            stdout.extend_from_slice(&output.stdout);
            stderr.extend_from_slice(&output.stderr);
            exit_code = output.exit_code;
        }

        Ok(CommandOutput {
            stdout,
            stderr,
            exit_code,
        })
    }
}
