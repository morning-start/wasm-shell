//! Module registry and command dispatch.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use wasmtime::Engine;

use crate::expand::{expand_word, has_unquoted_glob, Vars};
use crate::parse::{self, ListOp, ParseError, Pipeline, Redirect, RedirectOp, SimpleCommand};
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
    Redirect(String),
    Expansion(String),
}

impl ShellError {
    pub fn exit_code(&self) -> i32 {
        match self {
            ShellError::Parse(_) => 2,
            ShellError::NotFound(_) => 127,
            ShellError::Module { .. } => 70,
            ShellError::Redirect(_) => 1,
            ShellError::Expansion(_) => 2,
        }
    }
}

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShellError::Parse(err) => write!(f, "{err}"),
            ShellError::NotFound(command) => write!(f, "{command}: command not found"),
            ShellError::Module { command, source } => write!(f, "{command}: {source}"),
            ShellError::Redirect(message) => write!(f, "{message}"),
            ShellError::Expansion(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for ShellError {}

impl From<ParseError> for ShellError {
    fn from(err: ParseError) -> Self {
        ShellError::Parse(err)
    }
}

/// Shell-side variables and the status of the previous command.
#[derive(Debug, Clone)]
pub struct Session {
    pub vars: Vars,
    pub last_status: u32,
}

impl Session {
    pub fn new(vars: &Vars) -> Self {
        Self {
            vars: vars.clone(),
            last_status: 0,
        }
    }
}

fn expand_command(
    command: &SimpleCommand,
    session: &Session,
    sandbox: &Sandbox,
) -> Result<SimpleCommand, ShellError> {
    let mut assignments = Vec::with_capacity(command.assignments.len());
    for (name, raw) in &command.assignments {
        let value = expand_word(raw, &session.vars, session.last_status)
            .map_err(|err| ShellError::Expansion(err.to_string()))?;
        assignments.push((name.clone(), value));
    }

    let mut argv = Vec::with_capacity(command.argv.len());
    for word in &command.argv {
        let expanded = expand_word(word, &session.vars, session.last_status)
            .map_err(|err| ShellError::Expansion(err.to_string()))?;
        let glob = has_unquoted_glob(word);
        if glob {
            match sandbox.glob(&expanded) {
                Ok(matches) if !matches.is_empty() => argv.extend(matches),
                _ => argv.push(expanded),
            }
        } else {
            argv.push(expanded);
        }
    }

    let mut redirects = Vec::with_capacity(command.redirects.len());
    for redirect in &command.redirects {
        redirects.push(Redirect {
            fd: redirect.fd,
            op: redirect.op,
            target: expand_word(&redirect.target, &session.vars, session.last_status)
                .map_err(|err| ShellError::Expansion(err.to_string()))?,
        });
    }

    Ok(SimpleCommand {
        assignments,
        argv,
        redirects,
    })
}

/// File targets for one command's redirections, resolved against the sandbox.
#[derive(Default)]
struct RedirectPlan {
    stdin: Option<PathBuf>,
    stdout: Option<(PathBuf, bool)>,
    stderr: Option<(PathBuf, bool)>,
    merge_stderr_into_stdout: bool,
    merge_stdout_into_stderr: bool,
}

impl RedirectPlan {
    fn build(redirects: &[Redirect], sandbox: &Sandbox) -> anyhow::Result<Self> {
        let mut plan = Self::default();

        for redirect in redirects {
            match redirect.op {
                RedirectOp::Read => {
                    plan.stdin = Some(sandbox.resolve_host(&redirect.target, false)?);
                }
                RedirectOp::Write | RedirectOp::Append => {
                    let append = redirect.op == RedirectOp::Append;
                    let path = sandbox.resolve_host(&redirect.target, true)?;
                    match redirect.fd {
                        1 => {
                            plan.stdout = Some((path, append));
                            plan.merge_stderr_into_stdout = false;
                        }
                        2 => {
                            plan.stderr = Some((path, append));
                            plan.merge_stdout_into_stderr = false;
                        }
                        _ => anyhow::bail!("redirection on fd {}", redirect.fd),
                    }
                }
                RedirectOp::Dup => match (redirect.fd, redirect.target.as_str()) {
                    (2, "1") => {
                        plan.stderr = None;
                        plan.merge_stderr_into_stdout = true;
                        plan.merge_stdout_into_stderr = false;
                    }
                    (1, "2") => {
                        plan.stdout = None;
                        plan.merge_stdout_into_stderr = true;
                        plan.merge_stderr_into_stdout = false;
                    }
                    _ => anyhow::bail!("unsupported dup: {}>&{}", redirect.fd, redirect.target),
                },
            }
        }

        Ok(plan)
    }

    fn read_stdin(&self, stdin: &[u8]) -> anyhow::Result<Vec<u8>> {
        match &self.stdin {
            Some(path) => {
                std::fs::read(path).map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))
            }
            None => Ok(stdin.to_vec()),
        }
    }

    fn open_outputs(&self) -> anyhow::Result<(Option<File>, Option<File>)> {
        let stdout = self
            .stdout
            .as_ref()
            .map(|(path, append)| open_output(path, *append))
            .transpose()?;
        let stderr = self
            .stderr
            .as_ref()
            .map(|(path, append)| open_output(path, *append))
            .transpose()?;
        Ok((stdout, stderr))
    }

    fn apply(&self, mut output: CommandOutput) -> anyhow::Result<CommandOutput> {
        if self.merge_stderr_into_stdout {
            output.stdout.extend_from_slice(&output.stderr);
            output.stderr.clear();
        }
        if self.merge_stdout_into_stderr {
            output.stderr.extend_from_slice(&output.stdout);
            output.stdout.clear();
        }
        Ok(output)
    }
}

fn open_output(path: &Path, append: bool) -> anyhow::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    if append {
        options.append(true);
    } else {
        options.truncate(true);
    }
    options
        .open(path)
        .map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))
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

    /// Execute one simple command, applying its redirections.
    pub fn exec(&self, command: &SimpleCommand, stdin: &[u8]) -> Result<CommandOutput, ShellError> {
        let plan = RedirectPlan::build(&command.redirects, &self.sandbox)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;
        let stdin = plan
            .read_stdin(stdin)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;
        let (mut stdout_file, mut stderr_file) = plan
            .open_outputs()
            .map_err(|err| ShellError::Redirect(err.to_string()))?;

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

        let output = module
            .exec(&self.engine, &command.argv, &stdin, &self.sandbox)
            .map_err(|source| ShellError::Module {
                command: name.clone(),
                source,
            })?;
        let mut output = plan
            .apply(output)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;

        if let Some(file) = stdout_file.as_mut() {
            file.write_all(&output.stdout)
                .map_err(|err| ShellError::Redirect(err.to_string()))?;
            file.flush()
                .map_err(|err| ShellError::Redirect(err.to_string()))?;
            output.stdout.clear();
        }
        if let Some(file) = stderr_file.as_mut() {
            file.write_all(&output.stderr)
                .map_err(|err| ShellError::Redirect(err.to_string()))?;
            file.flush()
                .map_err(|err| ShellError::Redirect(err.to_string()))?;
            output.stderr.clear();
        }

        Ok(output)
    }

    /// Run one pipeline: feed each command's stdout into the next command's
    /// stdin. stderr is collected in order; the exit code is the last
    /// command's (bash's default, before `pipefail`).
    fn exec_pipeline(
        &self,
        pipeline: &Pipeline,
        stdin: &[u8],
        session: &mut Session,
    ) -> Result<CommandOutput, ShellError> {
        let mut input = stdin.to_vec();
        let mut stderr = Vec::new();
        let last = pipeline.commands.len();

        for (index, command) in pipeline.commands.iter().enumerate() {
            let expanded = expand_command(command, session, &self.sandbox)?;

            if expanded.argv.is_empty() {
                // Pure assignment: update the session and apply redirects
                // (bash creates/truncates the target even for assignments).
                for (name, value) in &expanded.assignments {
                    session.vars.set(name.clone(), value.clone());
                }
                let plan = RedirectPlan::build(&expanded.redirects, &self.sandbox)
                    .map_err(|err| ShellError::Redirect(err.to_string()))?;
                plan.open_outputs()
                    .map_err(|err| ShellError::Redirect(err.to_string()))?;
                session.last_status = 0;
                input = Vec::new();
                if index + 1 == last {
                    return Ok(CommandOutput {
                        stdout: input,
                        stderr,
                        exit_code: 0,
                    });
                }
                continue;
            }

            let output = self.exec(&expanded, &input)?;
            session.last_status = output.exit_code;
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

    /// Parse and execute a line with an initially empty variable set.
    pub fn run_line(&self, line: &str, stdin: &[u8]) -> Result<CommandOutput, ShellError> {
        self.run_line_with(line, stdin, &Vars::default())
    }

    /// Parse and execute a line: newline-separated pipelines, each getting the
    /// same stdin; output and stderr are concatenated. Variables and `$?`
    /// persist across the pipelines of one line.
    pub fn run_line_with(
        &self,
        line: &str,
        stdin: &[u8],
        vars: &Vars,
    ) -> Result<CommandOutput, ShellError> {
        let items = parse::parse_line(line)?;
        let mut session = Session::new(vars);
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_code = 0;
        let mut should_run = true;

        for item in items {
            if should_run {
                match self.exec_pipeline(&item.pipeline, stdin, &mut session) {
                    Ok(output) => {
                        stdout.extend_from_slice(&output.stdout);
                        stderr.extend_from_slice(&output.stderr);
                        exit_code = output.exit_code;
                        session.last_status = exit_code;
                    }
                    // "command not found" and module failures are ordinary
                    // command failures: report them and let the list continue.
                    Err(err @ (ShellError::NotFound(_) | ShellError::Module { .. })) => {
                        let message = format!("wasm-shell: {err}\n");
                        stderr.extend_from_slice(message.as_bytes());
                        exit_code = err.exit_code() as u32;
                        session.last_status = exit_code;
                    }
                    Err(err) => return Err(err),
                }
            }

            should_run = match item.op {
                ListOp::Sequence => true,
                ListOp::And => session.last_status == 0,
                ListOp::Or => session.last_status != 0,
            };
        }

        Ok(CommandOutput {
            stdout,
            stderr,
            exit_code,
        })
    }
}
