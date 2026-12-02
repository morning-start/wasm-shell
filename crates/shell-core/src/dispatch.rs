//! Module registry and command dispatch.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command as ProcessCommand, Stdio};

use wasmtime::Engine;

use crate::expand::{
    expand_fields, expand_word_with, field_has_glob, has_unquoted_glob, word_has_quote,
    ExpandError, Vars,
};
use crate::parse::{
    self, Command, ListItem, ListOp, ParseError, Pipeline, Redirect, RedirectOp, SimpleCommand,
};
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
    GlobNoMatch(String),
    Exit(u32),
}

impl ShellError {
    pub fn exit_code(&self) -> i32 {
        match self {
            ShellError::Parse(_) => 2,
            ShellError::NotFound(_) => 127,
            ShellError::Module { .. } => 70,
            ShellError::Redirect(_) => 1,
            ShellError::Expansion(_) => 2,
            ShellError::GlobNoMatch(_) => 1,
            ShellError::Exit(code) => *code as i32,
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
            ShellError::GlobNoMatch(pattern) => write!(f, "{pattern}: no match"),
            ShellError::Exit(code) => write!(f, "exit {code}"),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopControl {
    Break,
    Continue,
}

pub struct Session {
    pub vars: Vars,
    pub last_status: u32,
    pub exit_requested: Option<u32>,
    pub loop_control: Option<LoopControl>,
    pub errexit: bool,
    pub cwd: String,
    pub functions: BTreeMap<String, Vec<ListItem>>,
    pub function_depth: u32,
    pub return_requested: Option<u32>,
    pub pipefail: bool,
    pub exports: BTreeMap<String, String>,
    pub jobs: Vec<Job>,
    pub next_job_id: u32,
    pub traps: BTreeMap<String, String>,
    pub exit_trap_ran: bool,
    pub err_trap_running: bool,
    pub local_frames: Vec<BTreeMap<String, Option<String>>>,
    pub nullglob: bool,
    pub dotglob: bool,
    pub failglob: bool,
    /// Seed for the RANDOM pseudo-random stream.
    pub rng: u64,
    /// Monotonic start instant used by SECONDS.
    pub started: std::time::Instant,
}

pub struct Job {
    pub id: u32,
    pub command: String,
    pub child: Child,
    pub done: bool,
}

impl Session {
    pub fn new(vars: &Vars) -> Self {
        Self {
            vars: vars.clone(),
            last_status: 0,
            exit_requested: None,
            loop_control: None,
            errexit: false,
            cwd: "/".to_string(),
            functions: BTreeMap::new(),
            function_depth: 0,
            return_requested: None,
            pipefail: false,
            exports: BTreeMap::new(),
            jobs: Vec::new(),
            next_job_id: 1,
            traps: BTreeMap::new(),
            exit_trap_ran: false,
            err_trap_running: false,
            local_frames: Vec::new(),
            nullglob: false,
            dotglob: false,
            failglob: false,
            rng: seed_rng(),
            started: std::time::Instant::now(),
        }
    }

    /// Refresh RANDOM and SECONDS before expanding one command, so shell
    /// code sees a new value on each expansion like Bash does.
    pub fn refresh_dynamic_vars(&mut self) {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        self.vars.set("RANDOM", (x % 32768).to_string());
        self.vars
            .set("SECONDS", self.started.elapsed().as_secs().to_string());
    }
}

fn seed_rng() -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    let pid = std::process::id() as u64;
    let seed = nanos ^ pid.wrapping_mul(0x2545_F491_4F6C_DD1D);
    if seed == 0 {
        0x9E37_79B9_7F4A_7C15
    } else {
        seed
    }
}

/// Where one of the shell's output streams currently points.
#[derive(Clone, Debug)]
enum StreamTarget {
    Stdout,
    Stderr,
    File(PathBuf, bool),
}

enum StdinSource {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// Resolved redirections for one command. Fd targets are tracked in order, so
/// `2>&1 > f` and `> f 2>&1` differ like they do in bash.
struct RedirectPlan {
    stdin: Option<StdinSource>,
    stdout: StreamTarget,
    stderr: StreamTarget,
}

impl Default for RedirectPlan {
    fn default() -> Self {
        Self {
            stdin: None,
            stdout: StreamTarget::Stdout,
            stderr: StreamTarget::Stderr,
        }
    }
}

impl RedirectPlan {
    fn build(redirects: &[Redirect], sandbox: &Sandbox) -> anyhow::Result<Self> {
        let mut plan = Self::default();

        for redirect in redirects {
            match redirect.op {
                RedirectOp::HereDoc(_) => {
                    plan.stdin = Some(StdinSource::Bytes(redirect.target.clone().into_bytes()));
                }
                RedirectOp::Read => {
                    plan.stdin = Some(StdinSource::File(
                        sandbox.resolve_host(&redirect.target, false)?,
                    ));
                }
                RedirectOp::Write | RedirectOp::Append => {
                    let append = redirect.op == RedirectOp::Append;
                    let path = sandbox.resolve_host(&redirect.target, true)?;
                    match redirect.fd {
                        1 => plan.stdout = StreamTarget::File(path, append),
                        2 => plan.stderr = StreamTarget::File(path, append),
                        _ => anyhow::bail!("redirection on fd {}", redirect.fd),
                    }
                }
                RedirectOp::Dup => match (redirect.fd, redirect.target.as_str()) {
                    (2, "1") => plan.stderr = plan.stdout.clone(),
                    (1, "2") => plan.stdout = plan.stderr.clone(),
                    _ => anyhow::bail!("unsupported dup: {}>&{}", redirect.fd, redirect.target),
                },
            }
        }

        Ok(plan)
    }

    fn read_stdin(&self, stdin: &[u8]) -> anyhow::Result<Vec<u8>> {
        match &self.stdin {
            Some(StdinSource::File(path)) => {
                std::fs::read(path).map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))
            }
            Some(StdinSource::Bytes(bytes)) => Ok(bytes.clone()),
            None => Ok(stdin.to_vec()),
        }
    }

    fn open_outputs(&self) -> anyhow::Result<(Option<File>, Option<File>)> {
        let shared = match (&self.stdout, &self.stderr) {
            (StreamTarget::File(left, _), StreamTarget::File(right, _)) => left == right,
            _ => false,
        };
        let stdout = match &self.stdout {
            StreamTarget::File(path, append) => Some(open_output(path, *append)?),
            _ => None,
        };
        let stderr = if shared {
            None
        } else {
            match &self.stderr {
                StreamTarget::File(path, append) => Some(open_output(path, *append)?),
                _ => None,
            }
        };
        Ok((stdout, stderr))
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
    native: bool,
    /// Decoded components, keyed by command name. `Component` clones are cheap
    /// (an Arc inside), so handing out a clone per call costs nothing.
    module_cache: std::sync::Arc<std::sync::Mutex<BTreeMap<String, Module>>>,
    #[cfg(windows)]
    job: Option<crate::job::JobObject>,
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

        // A missing modules directory is not an error: the shell still has
        // builtins and native commands, and a fresh checkout has no built
        // modules yet. Only an unreadable-but-present directory is reported.
        let read_dir = match std::fs::read_dir(dir) {
            Ok(read_dir) => Some(read_dir),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => {
                return Err(anyhow::anyhow!(
                    "reading modules directory {}: {err}",
                    dir.display()
                ))
            }
        };
        for entry in read_dir.into_iter().flatten() {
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
            native: false,
            module_cache: std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            #[cfg(windows)]
            job: crate::job::JobObject::new(),
        })
    }

    /// Allow falling back to native processes from PATH. Off by default;
    /// the CLI enables it for the normal Bash shell and disables it for
    /// sandboxed use.
    pub fn allow_native(mut self, allow: bool) -> Self {
        self.native = allow;
        self
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn sandbox(&self) -> &Sandbox {
        &self.sandbox
    }

    /// Windows only: the configured (process memory, job memory, process count)
    /// limits, for diagnostics and tests.
    #[cfg(windows)]
    pub fn job_limits(&self) -> Option<(u64, u64, u32)> {
        self.job.as_ref().and_then(|job| job.limits())
    }

    #[cfg(windows)]
    pub fn job_cpu_rate(&self) -> Option<u32> {
        self.job.as_ref().and_then(|job| job.cpu_rate())
    }

    /// Windows only: reconfigure the Job Object limits used for native
    /// children. Memory values are in bytes; CPU rate is hundredths of a
    /// percent (5000 = 50%).
    #[cfg(windows)]
    pub fn with_job_limits(
        self,
        process_memory: u64,
        job_memory: u64,
        processes: u32,
        cpu_rate: u32,
    ) -> Self {
        if let Some(job) = &self.job {
            job.set_limits(process_memory, job_memory, processes, cpu_rate);
        }
        self
    }

    /// The shell-side capability check for one command name.
    ///
    /// In sandbox mode (no native fallback) an external name would mean
    /// running untrusted host code, so it is refused with the documented
    /// permission-denied status instead of a silent 127. Wasm modules,
    /// builtins and functions keep working; with one wasm module on PATH the
    /// classic "command not found" status still applies.
    fn denial_for(&self, name: &str, session: &Session) -> Option<CommandOutput> {
        if self.native
            || self.resolve(name).is_some()
            || is_shell_builtin_name(name)
            || session.functions.contains_key(name)
        {
            return None;
        }
        let stderr = match Self::resolve_native(name) {
            Some(_) => {
                format!("wasm-shell: {name}: permission denied: native execution is disabled\n")
            }
            None if self.entries.is_empty() => format!("{name}: command not found\n"),
            None => format!("wasm-shell: {name}: command not found\n"),
        };
        let exit_code = if Self::resolve_native(name).is_some() {
            126
        } else {
            127
        };
        Some(CommandOutput {
            stdout: Vec::new(),
            stderr: stderr.into_bytes(),
            exit_code,
        })
    }

    /// Decode a component once and remember it. Keyed by command name, so
    /// replacing a module on disk needs a fresh registry.
    fn load_cached(&self, name: &str, path: &Path) -> anyhow::Result<Module> {
        if let Some(module) = self
            .module_cache
            .lock()
            .expect("module cache")
            .get(name)
            .cloned()
        {
            return Ok(module);
        }
        let module = Module::load(&self.engine, path)?;
        self.module_cache
            .lock()
            .expect("module cache")
            .insert(name.to_string(), module.clone());
        Ok(module)
    }

    pub fn commands(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn resolve(&self, command: &str) -> Option<&Path> {
        self.entries.get(command).map(PathBuf::as_path)
    }

    fn expand_command(
        &self,
        command: &SimpleCommand,
        session: &Session,
        sandbox: &Sandbox,
    ) -> Result<SimpleCommand, ShellError> {
        let mut assignments = Vec::with_capacity(command.assignments.len());
        for (name, raw) in &command.assignments {
            assignments.push((name.clone(), self.expand(raw, session)?));
        }

        let mut argv = Vec::with_capacity(command.argv.len());
        for word in &command.argv {
            let fields = self.expand_fields(word, session)?;
            argv.extend(self.glob_fields(
                word,
                fields,
                sandbox,
                session.nullglob,
                session.dotglob,
                session.failglob,
            )?);
        }

        let mut redirects = Vec::with_capacity(command.redirects.len());
        for redirect in &command.redirects {
            let target = match redirect.op {
                RedirectOp::HereDoc(expand) if !expand => redirect.target.clone(),
                _ => self.expand(&redirect.target, session)?,
            };
            redirects.push(Redirect {
                fd: redirect.fd,
                op: redirect.op,
                target,
            });
        }

        Ok(SimpleCommand {
            assignments,
            argv,
            redirects,
        })
    }

    fn substitution<'a>(
        &'a self,
        vars: &'a Vars,
        cwd: String,
    ) -> impl FnMut(&str) -> Result<String, ExpandError> + 'a {
        thread_local! {
            static DEPTH: Cell<u32> = const { Cell::new(0) };
        }

        move |inner: &str| {
            let depth = DEPTH.with(|cell| {
                let next = cell.get() + 1;
                cell.set(next);
                next
            });
            if depth > 16 {
                DEPTH.with(|cell| cell.set(cell.get() - 1));
                return Err(ExpandError("command substitution nesting too deep".into()));
            }
            let mut child = Session::new(vars);
            child.cwd = cwd.clone();
            let result = self.run_line_in_session(inner, &[], &mut child);
            DEPTH.with(|cell| cell.set(cell.get() - 1));
            let output = result.map_err(|err| ExpandError(err.to_string()))?;
            let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
            while text.ends_with('\n') || text.ends_with('\r') {
                text.pop();
            }
            Ok(text)
        }
    }

    fn expand(&self, raw: &str, session: &Session) -> Result<String, ShellError> {
        let mut subst = self.substitution(&session.vars, session.cwd.clone());
        expand_word_with(raw, &session.vars, session.last_status, &mut subst)
            .map_err(|err| ShellError::Expansion(err.to_string()))
    }

    fn expand_fields(&self, raw: &str, session: &Session) -> Result<Vec<String>, ShellError> {
        let mut subst = self.substitution(&session.vars, session.cwd.clone());
        expand_fields(raw, &session.vars, session.last_status, &mut subst)
            .map_err(|err| ShellError::Expansion(err.to_string()))
    }

    fn glob_fields(
        &self,
        raw: &str,
        fields: Vec<String>,
        sandbox: &Sandbox,
        nullglob: bool,
        dotglob: bool,
        failglob: bool,
    ) -> Result<Vec<String>, ShellError> {
        if word_has_quote(raw) {
            return Ok(fields);
        }
        let mut out = Vec::new();
        for field in fields {
            let mut matched = false;
            if has_unquoted_glob(raw) || field_has_glob(&field) {
                match sandbox.glob(&field) {
                    Ok(matches) if !matches.is_empty() => {
                        matched = true;
                        if dotglob {
                            out.extend(matches);
                        } else {
                            out.extend(matches.into_iter().filter(|name| {
                                !name.rsplit('/').next().unwrap_or("").starts_with('.')
                            }));
                            if out.is_empty() && !nullglob {
                                out.push(field);
                            }
                        }
                    }
                    _ if failglob => return Err(ShellError::GlobNoMatch(field.clone())),
                    _ if nullglob => {}
                    _ => out.push(field),
                }
            } else {
                out.push(field);
            }
            let _ = matched;
        }
        Ok(out)
    }

    /// Execute one simple command, applying its redirections.
    pub fn exec(
        &self,
        command: &SimpleCommand,
        stdin: &[u8],
        sandbox: &Sandbox,
    ) -> Result<CommandOutput, ShellError> {
        self.exec_with_env(command, stdin, sandbox, &BTreeMap::new())
    }

    pub fn exec_with_env(
        &self,
        command: &SimpleCommand,
        stdin: &[u8],
        sandbox: &Sandbox,
        env: &BTreeMap<String, String>,
    ) -> Result<CommandOutput, ShellError> {
        let plan = RedirectPlan::build(&command.redirects, sandbox)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;
        let stdin = plan
            .read_stdin(stdin)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;
        let (stdout_file, stderr_file) = plan
            .open_outputs()
            .map_err(|err| ShellError::Redirect(err.to_string()))?;

        let name = command
            .argv
            .first()
            .ok_or(ShellError::Parse(ParseError::Empty))?;

        if let Some(result) = builtin(name, &command.argv, sandbox) {
            let output = result?;
            return self.finish(plan, output, stdout_file, stderr_file);
        }

        let Some(path) = self.resolve(name) else {
            if self.native {
                let output = self.exec_native(name, &command.argv, &stdin, sandbox, env)?;
                return self.finish(plan, output, stdout_file, stderr_file);
            }
            return Err(ShellError::NotFound(name.clone()));
        };

        // Decoding a component costs ~26 ms; the call itself is under 1 ms.
        // Cache the decoded component so repeated commands in one session do
        // not pay for it twice.
        let module = self
            .load_cached(name, path)
            .map_err(|source| ShellError::Module {
                command: name.clone(),
                source,
            })?;

        let output = module
            .exec(&self.engine, &command.argv, &stdin, sandbox)
            .map_err(|source| ShellError::Module {
                command: name.clone(),
                source,
            })?;
        self.finish(plan, output, stdout_file, stderr_file)
    }

    fn exec_native(
        &self,
        name: &str,
        argv: &[String],
        stdin: &[u8],
        sandbox: &Sandbox,
        env: &BTreeMap<String, String>,
    ) -> Result<CommandOutput, ShellError> {
        use std::io::Write;

        if crate::interrupt::take() {
            return Ok(CommandOutput {
                stdout: Vec::new(),
                stderr: b"interrupted\n".to_vec(),
                exit_code: 130,
            });
        }

        let mut command = self.native_command(argv, sandbox, env);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = match command.spawn() {
            Ok(child) => {
                #[cfg(windows)]
                if let Some(job) = &self.job {
                    job.assign(&child);
                }
                child
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("{name}: command not found\n").into_bytes(),
                    exit_code: 127,
                })
            }
            Err(err) => {
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("{name}: {err}\n").into_bytes(),
                    exit_code: 126,
                })
            }
        };
        if let Some(mut pipe) = child.stdin.take() {
            pipe.write_all(stdin)
                .map_err(|err| ShellError::Expansion(format!("{name}: writing stdin: {err}")))?;
        }
        let (status, stdout, mut stderr, interrupted) = wait_native(child, name)?;
        let mut exit_code = status.code().unwrap_or(1).max(0) as u32;
        if interrupted {
            exit_code = 130;
            stderr.extend_from_slice(b"interrupted\n");
        }
        Ok(CommandOutput {
            stdout,
            stderr,
            exit_code,
        })
    }

    fn exec_source(
        &self,
        target: &str,
        args: &[String],
        session: &mut Session,
    ) -> Result<CommandOutput, ShellError> {
        let sandbox = self
            .sandbox
            .with_cwd(&session.cwd)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;
        let path = match sandbox.resolve_host(target, false) {
            Ok(path) => path,
            Err(err) => {
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("source: {err}\n").into_bytes(),
                    exit_code: 1,
                })
            }
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("source: {}: {err}\n", path.display()).into_bytes(),
                    exit_code: 1,
                })
            }
        };

        let saved: Vec<Option<String>> = (1..=9)
            .map(|index| session.vars.remove(&index.to_string()))
            .collect();
        for (index, arg) in args.iter().take(9).enumerate() {
            session.vars.set((index + 1).to_string(), arg.clone());
        }
        let result = self.run_line_in_session(&text, &[], session);
        for (index, value) in saved.into_iter().enumerate() {
            let name = (index + 1).to_string();
            match value {
                Some(value) => session.vars.set(name, value),
                None => {
                    session.vars.remove(&name);
                }
            }
        }
        result
    }

    fn native_command(
        &self,
        argv: &[String],
        sandbox: &Sandbox,
        env: &BTreeMap<String, String>,
    ) -> ProcessCommand {
        let name = &argv[0];
        let (program, use_cmd) =
            Self::resolve_native(name).unwrap_or_else(|| (PathBuf::from(name), false));
        let is_powershell = program
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.eq_ignore_ascii_case("ps1"))
            .unwrap_or(false);
        let mut command = if is_powershell {
            let mut command = ProcessCommand::new("powershell");
            command
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(&program)
                .args(&argv[1..]);
            command
        } else if use_cmd {
            let mut line = quote_cmd_arg(&program.to_string_lossy());
            for arg in &argv[1..] {
                line.push(' ');
                line.push_str(&quote_cmd_arg(arg));
            }
            let mut command = ProcessCommand::new("cmd");
            command.arg("/C").arg(line);
            command
        } else {
            let mut command = ProcessCommand::new(&program);
            command.args(&argv[1..]);
            command
        };
        // Native children inherit nothing by accident: the host environment
        // is not passed through, only what the session exported. Forwarding
        // every variable leaks credentials into every child process.
        command.env_clear();
        command.envs(env);
        // Windows needs a few variables to find DLLs and the system directory;
        // without them cmd.exe and powershell fail in surprising ways.
        for passthrough in [
            "SystemRoot",
            "SystemDrive",
            "windir",
            "TEMP",
            "TMP",
            "PATHEXT",
            "COMSPEC",
            "PATH",
        ] {
            if let Ok(value) = std::env::var(passthrough) {
                command.env(passthrough, value);
            }
        }
        command.current_dir(&sandbox.cwd_mount().host);
        command
    }

    /// Last stage of a mixed pipeline: run a native command and copy its
    /// stdout straight into the caller instead of buffering it.
    fn stream_sink_command(
        &self,
        expanded: &SimpleCommand,
        input: &[u8],
        session: &Session,
        sandbox: &Sandbox,
        index: usize,
        last: usize,
        stages: usize,
    ) -> Result<Option<CommandOutput>, ShellError> {
        // Only single-stage pipelines that were reached through a mixed
        // pipeline benefit: a lone native command must keep collecting
        // stdout for the caller.
        if stages < 2 || index + 1 != last || !expanded.redirects.is_empty() {
            return Ok(None);
        }
        if crate::interrupt::take() {
            return Ok(Some(CommandOutput {
                stdout: Vec::new(),
                stderr: b"interrupted\n".to_vec(),
                exit_code: 130,
            }));
        }
        let Some(name) = expanded.argv.first() else {
            return Ok(None);
        };
        if is_shell_builtin_name(name)
            || session.functions.contains_key(name)
            || self.resolve(name).is_some()
        {
            return Ok(None);
        }
        let mut command = self.native_command(&expanded.argv, sandbox, &session.exports);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(_) => return Ok(None),
        };
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(input);
        }
        let status = child.wait().map_err(|err| ShellError::Module {
            command: name.clone(),
            source: anyhow::anyhow!("{err}"),
        })?;
        Ok(Some(CommandOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: status.code().unwrap_or(1).max(0) as u32,
        }))
    }

    /// Expand and stream a pipeline whose stages are all native commands.
    /// Expansion happens before any stage runs, matching Bash's pipeline
    /// expansion order. Anything with redirects, assignments, builtins or
    /// wasm modules keeps the buffered path.
    fn streamable_native(
        &self,
        pipeline: &Pipeline,
        session: &Session,
        sandbox: &Sandbox,
    ) -> Option<Vec<SimpleCommand>> {
        if pipeline.commands.is_empty() {
            return None;
        }
        let mut expanded = Vec::with_capacity(pipeline.commands.len());
        for command in &pipeline.commands {
            if !command.assignments.is_empty() || !command.redirects.is_empty() {
                return None;
            }
            let command = self.expand_command(command, session, sandbox).ok()?;
            if command.argv.is_empty() {
                return None;
            }
            let name = command.argv[0].as_str();
            if is_shell_builtin_name(name)
                || session.functions.contains_key(name)
                || self.resolve(name).is_some()
            {
                return None;
            }
            expanded.push(command);
        }
        Some(expanded)
    }

    fn exec_native_pipeline(
        &self,
        commands: &[SimpleCommand],
        stdin: &[u8],
        session: &mut Session,
        sandbox: &Sandbox,
    ) -> Result<CommandOutput, ShellError> {
        use std::io::Write;

        let last = commands.len() - 1;
        let mut children: Vec<Child> = Vec::with_capacity(commands.len());
        let mut previous: Option<ChildStdout> = None;
        for (index, command) in commands.iter().enumerate() {
            let mut command = self.native_command(&command.argv, sandbox, &session.exports);
            command.stdin(if index == 0 {
                Stdio::piped()
            } else {
                Stdio::from(previous.take().expect("previous stdout"))
            });
            command.stdout(Stdio::piped());
            command.stderr(if index == last {
                Stdio::piped()
            } else {
                Stdio::inherit()
            });
            let mut child = command.spawn().map_err(|err| {
                ShellError::Expansion(format!("{}: {err}", commands[index].argv[0]))
            })?;
            #[cfg(windows)]
            if let Some(job) = &self.job {
                job.assign(&child);
            }
            if index != last {
                previous = child.stdout.take();
            }
            children.push(child);
        }

        // Feed stdin from a thread: a child that writes more than a pipe
        // buffer before reading would otherwise deadlock with this write.
        let feeder = children[0].stdin.take().map(|mut pipe| {
            let stdin = stdin.to_vec();
            std::thread::spawn(move || {
                let _ = pipe.write_all(&stdin);
            })
        });
        let last_child = children.pop().expect("pipeline");
        let (status, stdout, mut stderr, interrupted) = wait_native(last_child, "pipeline")?;
        for mut child in children {
            if interrupted {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        if let Some(feeder) = feeder {
            let _ = feeder.join();
        }
        let mut exit_code = status.code().unwrap_or(1).max(0) as u32;
        if interrupted {
            exit_code = 130;
            stderr.extend_from_slice(b"interrupted\n");
        }
        Ok(CommandOutput {
            stdout,
            stderr,
            exit_code,
        })
    }

    #[cfg(windows)]
    fn resolve_native(name: &str) -> Option<(PathBuf, bool)> {
        let path = std::env::var_os("PATH")?;
        let pathext =
            std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
        resolve_native_in(name, &path, &pathext)
    }

    #[cfg(not(windows))]
    fn resolve_native(_name: &str) -> Option<(PathBuf, bool)> {
        None
    }

    fn finish(
        &self,
        plan: RedirectPlan,
        mut output: CommandOutput,
        mut stdout_file: Option<File>,
        mut stderr_file: Option<File>,
    ) -> Result<CommandOutput, ShellError> {
        let stdout_bytes = std::mem::take(&mut output.stdout);
        let stderr_bytes = std::mem::take(&mut output.stderr);

        match &plan.stdout {
            StreamTarget::File(..) => {
                if let Some(file) = stdout_file.as_mut() {
                    file.write_all(&stdout_bytes)
                        .map_err(|err| ShellError::Redirect(err.to_string()))?;
                    file.flush()
                        .map_err(|err| ShellError::Redirect(err.to_string()))?;
                }
            }
            StreamTarget::Stderr => output.stderr.extend_from_slice(&stdout_bytes),
            StreamTarget::Stdout => output.stdout.extend_from_slice(&stdout_bytes),
        }

        match &plan.stderr {
            StreamTarget::File(..) => {
                if let Some(file) = stderr_file.as_mut() {
                    file.write_all(&stderr_bytes)
                        .map_err(|err| ShellError::Redirect(err.to_string()))?;
                    file.flush()
                        .map_err(|err| ShellError::Redirect(err.to_string()))?;
                } else if let Some(file) = stdout_file.as_mut() {
                    file.write_all(&stderr_bytes)
                        .map_err(|err| ShellError::Redirect(err.to_string()))?;
                    file.flush()
                        .map_err(|err| ShellError::Redirect(err.to_string()))?;
                }
            }
            StreamTarget::Stdout => output.stdout.extend_from_slice(&stderr_bytes),
            StreamTarget::Stderr => output.stderr.extend_from_slice(&stderr_bytes),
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
        let sandbox = self
            .sandbox
            .with_cwd(&session.cwd)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;
        if pipeline.commands.len() >= 2 {
            if let Some(commands) = self.streamable_native(pipeline, session, &sandbox) {
                return self.exec_native_pipeline(&commands, stdin, session, &sandbox);
            }
        }
        let mut input = stdin.to_vec();
        let mut stderr = Vec::new();
        let mut pipe_status = 0;
        let last = pipeline.commands.len();

        for (index, command) in pipeline.commands.iter().enumerate() {
            let expanded = self.expand_command(command, session, &sandbox)?;

            if let Some(denial) = expanded
                .argv
                .first()
                .and_then(|name| self.denial_for(name, session))
            {
                return Ok(denial);
            }

            if let Some(name) = expanded.argv.first().map(String::as_str) {
                if let Some(body) = session.functions.get(name).cloned() {
                    if session.function_depth >= 32 {
                        return Ok(CommandOutput {
                            stdout: Vec::new(),
                            stderr: b"wasm-shell: function nesting limit reached\n".to_vec(),
                            exit_code: 1,
                        });
                    }
                    let saved: Vec<Option<String>> = (1..=9)
                        .map(|index| session.vars.remove(&index.to_string()))
                        .collect();
                    for (index, arg) in expanded.argv.iter().skip(1).take(9).enumerate() {
                        session.vars.set((index + 1).to_string(), arg.clone());
                    }
                    session.function_depth += 1;
                    session.local_frames.push(BTreeMap::new());
                    let mut result = self.exec_items(&body, stdin, session)?;
                    if let Some(code) = session.return_requested.take() {
                        result.exit_code = code;
                    }
                    if let Some(frame) = session.local_frames.pop() {
                        for (name, previous) in frame {
                            match previous {
                                Some(value) => session.vars.set(name, value),
                                None => {
                                    session.vars.remove(&name);
                                }
                            }
                        }
                    }
                    session.function_depth -= 1;
                    for index in 1..=9 {
                        session.vars.remove(&index.to_string());
                        if let Some(Some(value)) = saved.get(index - 1) {
                            session.vars.set(index.to_string(), value.clone());
                        }
                    }
                    return Ok(result);
                }
            }

            if expanded.argv.first().map(String::as_str) == Some("return") {
                if session.function_depth == 0 {
                    return Ok(CommandOutput {
                        stdout: Vec::new(),
                        stderr: b"return: not in a function\n".to_vec(),
                        exit_code: 1,
                    });
                }
                let code = expanded
                    .argv
                    .get(1)
                    .and_then(|value| value.parse::<u32>().ok())
                    .unwrap_or(session.last_status);
                session.return_requested = Some(code);
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    exit_code: code,
                });
            }

            if expanded.argv.first().map(String::as_str) == Some("set") {
                let args = &expanded.argv[1..];
                let mut index = 0;
                while index < args.len() {
                    match args[index].as_str() {
                        "-e" => session.errexit = true,
                        "+e" => session.errexit = false,
                        "-u" => session.vars.set_nounset(true),
                        "+u" => session.vars.set_nounset(false),
                        "-o" | "+o" => {
                            let enabled = args[index] == "-o";
                            if args.get(index + 1).is_none() {
                                let mut stdout = String::new();
                                stdout.push_str(&format!(
                                    "errexit {}\n",
                                    if session.errexit { "on" } else { "off" }
                                ));
                                stdout.push_str(&format!(
                                    "nounset {}\n",
                                    if session.vars.nounset() { "on" } else { "off" }
                                ));
                                stdout.push_str(&format!(
                                    "pipefail {}\n",
                                    if session.pipefail { "on" } else { "off" }
                                ));
                                return Ok(CommandOutput {
                                    stdout: stdout.into_bytes(),
                                    stderr: Vec::new(),
                                    exit_code: 0,
                                });
                            }
                            index += 1;
                            match args.get(index).map(String::as_str) {
                                Some("pipefail") => session.pipefail = enabled,
                                Some(other) => {
                                    return Ok(CommandOutput {
                                        stdout: Vec::new(),
                                        stderr: format!("set: unsupported option {other}\n")
                                            .into_bytes(),
                                        exit_code: 2,
                                    })
                                }
                                None => {
                                    return Ok(CommandOutput {
                                        stdout: Vec::new(),
                                        stderr: b"set: -o requires an option name\n".to_vec(),
                                        exit_code: 2,
                                    })
                                }
                            }
                        }
                        other => {
                            return Ok(CommandOutput {
                                stdout: Vec::new(),
                                stderr: format!("set: unsupported option {other}\n").into_bytes(),
                                exit_code: 2,
                            })
                        }
                    }
                    index += 1;
                }
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    exit_code: 0,
                });
            }

            if expanded.argv.first().map(String::as_str) == Some("pwd") {
                let physical = expanded.argv.iter().any(|arg| arg == "-P");
                let target = if physical {
                    match self.sandbox.with_cwd(&session.cwd) {
                        Ok(view) => view.root_host.display().to_string(),
                        Err(_) => session.cwd.clone(),
                    }
                } else {
                    session.cwd.clone()
                };
                return Ok(CommandOutput {
                    stdout: format!("{target}\n").into_bytes(),
                    stderr: Vec::new(),
                    exit_code: 0,
                });
            }

            if expanded.argv.first().map(String::as_str) == Some("cd") {
                let requested_from = expanded.argv.get(1).map(String::as_str);
                let requested = match requested_from {
                    Some(value) => value,
                    None => session.vars.get("HOME").unwrap_or("/"),
                };
                let expanded_home = if requested == "~" {
                    session.vars.get("HOME").unwrap_or(requested).to_string()
                } else if let Some(rest) = requested.strip_prefix("~/") {
                    format!("{}/{}", session.vars.get("HOME").unwrap_or("/"), rest)
                } else {
                    requested.to_string()
                };
                let requested = expanded_home.as_str();
                let target = if requested == "-" {
                    match session.vars.get("OLDPWD") {
                        Some(value) => value.to_string(),
                        None => {
                            return Ok(CommandOutput {
                                stdout: Vec::new(),
                                stderr: b"cd: OLDPWD not set\n".to_vec(),
                                exit_code: 1,
                            })
                        }
                    }
                } else {
                    requested.to_string()
                };
                let next = normalize_cwd(&session.cwd, &target);
                return match self.sandbox.with_cwd(&next) {
                    Ok(_) => {
                        let previous = session.cwd.clone();
                        session.cwd = next.clone();
                        session.vars.set("OLDPWD", previous);
                        session.vars.set("PWD", next.clone());
                        session.last_status = 0;
                        Ok(CommandOutput {
                            stdout: if requested == "-" {
                                format!("{next}\n").into_bytes()
                            } else {
                                Vec::new()
                            },
                            stderr: Vec::new(),
                            exit_code: 0,
                        })
                    }
                    Err(err) => Ok(CommandOutput {
                        stdout: Vec::new(),
                        stderr: format!("cd: {err}\n").into_bytes(),
                        exit_code: 1,
                    }),
                };
            }

            if let Some(name) = expanded.argv.first().map(String::as_str) {
                if name == "break" || name == "continue" {
                    session.loop_control = Some(if name == "break" {
                        LoopControl::Break
                    } else {
                        LoopControl::Continue
                    });
                    return Ok(CommandOutput {
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                        exit_code: 0,
                    });
                }
            }

            if expanded.argv.first().map(String::as_str) == Some("exit") {
                let code = expanded
                    .argv
                    .get(1)
                    .and_then(|value| value.parse::<u32>().ok())
                    .unwrap_or(0);
                session.exit_requested = Some(code);
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    exit_code: code,
                });
            }

            if expanded.argv.is_empty() {
                // Pure assignment: update the session and apply redirects
                // (bash creates/truncates the target even for assignments).
                for (name, value) in &expanded.assignments {
                    set_shell_var(&mut session.vars, name, value);
                }
                let plan = RedirectPlan::build(&expanded.redirects, &sandbox)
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

            let output = if expanded.argv.first().map(String::as_str) == Some("printf") {
                printf_builtin(&expanded.argv, session)
            } else if expanded.argv.first().map(String::as_str) == Some("trap") {
                trap_builtin(&expanded.argv, session)
            } else if expanded.argv.first().map(String::as_str) == Some("jobs") {
                self.list_jobs(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("wait") {
                self.wait_jobs(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("kill") {
                self.kill_builtin(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("disown") {
                self.disown_builtin(&expanded.argv[1..], session)
            } else if matches!(
                expanded.argv.first().map(String::as_str),
                Some("fg" | "bg" | "coproc" | "suspend")
            ) {
                let name = expanded.argv.first().cloned().unwrap_or_default();
                CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("{name}: job control is not supported\n").into_bytes(),
                    exit_code: 2,
                }
            } else if expanded.argv.first().map(String::as_str) == Some("type") {
                self.type_builtin(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("shift") {
                shift_builtin(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("command") {
                self.command_builtin(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("local") {
                local_builtin(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("unset") {
                unset_builtin(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("shopt") {
                shopt_builtin(&expanded.argv[1..], session)
            } else if expanded.argv.first().map(String::as_str) == Some("[[") {
                let mut args: Vec<String> = expanded.argv[1..].to_vec();
                if args.last().map(String::as_str) != Some("]]") {
                    return Ok(CommandOutput {
                        stdout: Vec::new(),
                        stderr: b"[[ : missing ]]\n".to_vec(),
                        exit_code: 2,
                    });
                }
                args.pop();
                let mut argv = vec!["[".to_string()];
                argv.extend(args);
                argv.push("]".to_string());
                test_builtin(&argv, &sandbox)
            } else if matches!(
                expanded.argv.first().map(String::as_str),
                Some("source") | Some(".")
            ) {
                let target = expanded
                    .argv
                    .get(1)
                    .ok_or_else(|| ShellError::Expansion("source: filename required".into()))?
                    .clone();
                self.exec_source(&target, &expanded.argv[2..], session)?
            } else if expanded.argv.first().map(String::as_str) == Some("read") {
                read_builtin(&expanded.argv, &mut input, session)
            } else if expanded.argv.first().map(String::as_str) == Some("export") {
                if (expanded.argv.len() == 1
                    || expanded.argv.get(1).map(String::as_str) == Some("-p"))
                    && expanded.assignments.is_empty()
                {
                    let mut lines = String::new();
                    for (name, value) in &session.exports {
                        lines.push_str(&format!("declare -x {name}=\"{value}\"\n"));
                    }
                    if lines.is_empty() {
                        lines.push_str(&format!(
                            "{}",
                            session
                                .exports
                                .iter()
                                .map(|(name, value)| format!("export {name}={value}\n"))
                                .collect::<String>()
                        ));
                    }
                    CommandOutput {
                        stdout: lines.into_bytes(),
                        stderr: Vec::new(),
                        exit_code: 0,
                    }
                } else if expanded.argv.get(1).map(String::as_str) == Some("-n") {
                    for name in &expanded.argv[2..] {
                        session.exports.remove(name);
                    }
                    CommandOutput {
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                        exit_code: 0,
                    }
                } else {
                    for (name, value) in &expanded.assignments {
                        session.vars.set(name.clone(), value.clone());
                        session.exports.insert(name.clone(), value.clone());
                    }
                    for arg in &expanded.argv[1..] {
                        if let Some((name, value)) = arg.split_once('=') {
                            session.vars.set(name.to_string(), value.to_string());
                            session.exports.insert(name.to_string(), value.to_string());
                        } else if let Some(value) = session.vars.get(arg).map(str::to_string) {
                            session.exports.insert(arg.clone(), value);
                        }
                    }
                    CommandOutput {
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                        exit_code: 0,
                    }
                }
            } else if let Some(result) = self.stream_sink_command(
                &expanded,
                &input,
                session,
                &sandbox,
                index,
                last,
                pipeline.commands.len(),
            )? {
                result
            } else {
                self.exec_with_env(&expanded, &input, &sandbox, &session.exports)?
            };
            let mut output = output;
            if output.exit_code == 130 {
                if let Some(command) = session.traps.get("INT").cloned() {
                    if let Ok(items) = parse::parse_line(&command) {
                        if let Ok(trap_output) = self.exec_items(&items, &[], session) {
                            output.stdout.extend_from_slice(&trap_output.stdout);
                            output.stderr.extend_from_slice(&trap_output.stderr);
                        }
                    }
                }
            }
            session.last_status = output.exit_code;
            if output.exit_code != 0 {
                pipe_status = output.exit_code;
            }
            stderr.extend_from_slice(&output.stderr);
            input = output.stdout;
            if index + 1 == last {
                let exit_code = if session.pipefail && pipe_status != 0 {
                    pipe_status
                } else {
                    output.exit_code
                };
                return Ok(CommandOutput {
                    stdout: input,
                    stderr,
                    exit_code,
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

    /// Parse and execute a line: statements share stdin, variables and `$?`.
    pub fn run_line_with(
        &self,
        line: &str,
        stdin: &[u8],
        vars: &Vars,
    ) -> Result<CommandOutput, ShellError> {
        let mut session = Session::new(vars);
        self.run_line_in_session(line, stdin, &mut session)
    }

    /// Execute a line, streaming all-native pipelines directly to the
    /// process stdout/stderr instead of buffering them. Other commands fall
    /// back to [`Self::run_line_in_session`] and have their output written.
    pub fn run_line_streaming(
        &self,
        line: &str,
        stdin: &[u8],
        session: &mut Session,
    ) -> Result<u32, ShellError> {
        use std::io::Write;

        let items = parse::parse_line(line)?;
        if items.len() == 1 && items[0].op == ListOp::Sequence {
            if let Command::Simple(pipeline) = &items[0].command {
                let sandbox = self
                    .sandbox
                    .with_cwd(&session.cwd)
                    .map_err(|err| ShellError::Expansion(err.to_string()))?;
                if let Some(commands) = self.streamable_native(pipeline, session, &sandbox) {
                    let code = self.exec_native_inherit(
                        &commands, stdin, session, &sandbox, None, None, None,
                    )?;
                    session.last_status = code;
                    return Ok(code);
                }
                if let Some((commands, input, output)) =
                    self.streamable_native_read_redirect(pipeline, session, &sandbox)
                {
                    let code = self.exec_native_inherit(
                        &commands,
                        stdin,
                        session,
                        &sandbox,
                        Some(input),
                        output,
                        None,
                    )?;
                    session.last_status = code;
                    return Ok(code);
                }
                if let Some((commands, stdout, stderr)) =
                    self.streamable_native_redirected(pipeline, session, &sandbox)
                {
                    let code = self.exec_native_inherit(
                        &commands, stdin, session, &sandbox, None, stdout, stderr,
                    )?;
                    session.last_status = code;
                    return Ok(code);
                }
            }
        }
        let output = self.run_line_in_session(line, stdin, session)?;
        let _ = std::io::stdout().write_all(&output.stdout);
        let _ = std::io::stderr().write_all(&output.stderr);
        Ok(output.exit_code)
    }

    fn streamable_native_read_redirect(
        &self,
        pipeline: &Pipeline,
        session: &Session,
        sandbox: &Sandbox,
    ) -> Option<(Vec<SimpleCommand>, File, Option<File>)> {
        if pipeline.commands.is_empty() {
            return None;
        }
        let last = pipeline.commands.len() - 1;
        for (index, command) in pipeline.commands.iter().enumerate() {
            if index != last && !command.redirects.is_empty() {
                return None;
            }
        }
        let redirects = &pipeline.commands[last].redirects;
        if redirects.len() != 1 && redirects.len() != 2 {
            return None;
        }
        let read = redirects
            .iter()
            .find(|redirect| redirect.fd == 0 && redirect.op == RedirectOp::Read)?;
        let write = redirects.iter().find(|redirect| {
            redirect.fd == 1 && matches!(redirect.op, RedirectOp::Write | RedirectOp::Append)
        });
        let input_path = sandbox.resolve_host(&read.target, false).ok()?;
        let input = File::open(input_path).ok()?;
        let output = match write {
            Some(write) => {
                let output_path = sandbox.resolve_host(&write.target, true).ok()?;
                Some(open_output(&output_path, write.op == RedirectOp::Append).ok()?)
            }
            None if redirects.len() == 1 => None,
            None => return None,
        };
        let mut expanded = Vec::with_capacity(pipeline.commands.len());
        for command in &pipeline.commands {
            let command = self.expand_command(command, session, sandbox).ok()?;
            if command.argv.is_empty() {
                return None;
            }
            let name = command.argv[0].as_str();
            if is_shell_builtin_name(name)
                || session.functions.contains_key(name)
                || self.resolve(name).is_some()
            {
                return None;
            }
            expanded.push(command);
        }
        Some((expanded, input, output))
    }

    fn streamable_native_redirected(
        &self,
        pipeline: &Pipeline,
        session: &Session,
        sandbox: &Sandbox,
    ) -> Option<(Vec<SimpleCommand>, Option<File>, Option<File>)> {
        if pipeline.commands.is_empty() {
            return None;
        }
        let last = pipeline.commands.len() - 1;
        let mut stdout_target = false;
        let mut stderr_target = false;
        for (index, command) in pipeline.commands.iter().enumerate() {
            if index != last && !command.redirects.is_empty() {
                return None;
            }
            if index == last {
                if command.redirects.len() == 1 || command.redirects.len() == 2 {
                    let redirect = &command.redirects[0];
                    if !matches!(redirect.op, RedirectOp::Write | RedirectOp::Append) {
                        return None;
                    }
                    match redirect.fd {
                        1 => stdout_target = true,
                        2 => stderr_target = true,
                        _ => return None,
                    }
                } else {
                    return None;
                }
            }
        }
        let redirects = &pipeline.commands[last].redirects;
        let (stdout, stderr) = if redirects.len() == 1 {
            let plan = RedirectPlan::build(redirects, sandbox).ok()?;
            let (stdout, stderr) = plan.open_outputs().ok()?;
            if stdout_target {
                (Some(stdout?), None)
            } else if stderr_target {
                (None, Some(stderr?))
            } else {
                return None;
            }
        } else if redirects.len() == 2
            && redirects[0].fd == 1
            && matches!(redirects[0].op, RedirectOp::Write | RedirectOp::Append)
            && redirects[1].fd == 2
            && redirects[1].op == RedirectOp::Dup
            && redirects[1].target == "1"
        {
            let append = redirects[0].op == RedirectOp::Append;
            let path = sandbox.resolve_host(&redirects[0].target, true).ok()?;
            let file = open_output(&path, append).ok()?;
            let clone = file.try_clone().ok()?;
            (Some(file), Some(clone))
        } else if redirects.len() == 2
            && redirects[0].fd == 2
            && redirects[0].op == RedirectOp::Dup
            && redirects[0].target == "1"
            && redirects[1].fd == 1
            && matches!(redirects[1].op, RedirectOp::Write | RedirectOp::Append)
        {
            let append = redirects[1].op == RedirectOp::Append;
            let path = sandbox.resolve_host(&redirects[1].target, true).ok()?;
            let file = open_output(&path, append).ok()?;
            (Some(file), None)
        } else {
            return None;
        };
        let mut expanded = Vec::with_capacity(pipeline.commands.len());
        for command in &pipeline.commands {
            let command = self.expand_command(command, session, sandbox).ok()?;
            if command.argv.is_empty() {
                return None;
            }
            let name = command.argv[0].as_str();
            if is_shell_builtin_name(name)
                || session.functions.contains_key(name)
                || self.resolve(name).is_some()
            {
                return None;
            }
            expanded.push(command);
        }
        Some((expanded, stdout, stderr))
    }

    fn exec_native_inherit(
        &self,
        commands: &[SimpleCommand],
        stdin: &[u8],
        session: &mut Session,
        sandbox: &Sandbox,
        stdin_file: Option<File>,
        stdout_file: Option<File>,
        stderr_file: Option<File>,
    ) -> Result<u32, ShellError> {
        let mut stdin_file = stdin_file;
        let mut stdout_file = stdout_file;
        let mut stderr_file = stderr_file;
        use std::io::Write;

        let last = commands.len() - 1;
        let mut children: Vec<Child> = Vec::with_capacity(commands.len());
        let mut previous: Option<ChildStdout> = None;
        for (index, command) in commands.iter().enumerate() {
            let mut child_command = self.native_command(&command.argv, sandbox, &session.exports);
            child_command.stdin(if index == 0 {
                match stdin_file.take() {
                    Some(file) => Stdio::from(file),
                    None => Stdio::piped(),
                }
            } else {
                Stdio::from(previous.take().expect("previous stdout"))
            });
            child_command.stdout(if index == last {
                match stdout_file.take() {
                    Some(file) => Stdio::from(file),
                    None => Stdio::inherit(),
                }
            } else {
                Stdio::piped()
            });
            child_command.stderr(if index == last {
                match stderr_file.take() {
                    Some(file) => Stdio::from(file),
                    None => Stdio::inherit(),
                }
            } else {
                Stdio::inherit()
            });
            let mut child = child_command.spawn().map_err(|err| {
                ShellError::Expansion(format!("{}: {err}", commands[index].argv[0]))
            })?;
            #[cfg(windows)]
            if let Some(job) = &self.job {
                job.assign(&child);
            }
            if index != last {
                previous = child.stdout.take();
            }
            children.push(child);
        }
        if let Some(mut pipe) = children[0].stdin.take() {
            let _ = pipe.write_all(stdin);
        }
        let mut last_child = children.pop().expect("pipeline");
        let mut interrupted = false;
        let status = loop {
            if crate::interrupt::take() {
                interrupted = true;
                let _ = last_child.kill();
                break last_child
                    .wait()
                    .map_err(|err| ShellError::Expansion(format!("pipeline: waiting: {err}")))?;
            }
            if let Some(status) = last_child
                .try_wait()
                .map_err(|err| ShellError::Expansion(format!("pipeline: waiting: {err}")))?
            {
                break status;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        for mut child in children {
            if interrupted {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        if interrupted {
            Ok(130)
        } else {
            Ok(status.code().unwrap_or(1).max(0) as u32)
        }
    }

    /// Execute a line against an existing session, preserving variables,
    /// `$?` and the positional parameters across calls (used by the REPL).
    pub fn run_line_in_session(
        &self,
        line: &str,
        stdin: &[u8],
        session: &mut Session,
    ) -> Result<CommandOutput, ShellError> {
        let items = parse::parse_line(line)?;
        let mut output = self.exec_items(&items, stdin, session)?;
        if session.exit_requested.is_some() && !session.exit_trap_ran {
            session.exit_trap_ran = true;
            if let Some(command) = session.traps.get("EXIT").cloned() {
                if let Ok(items) = parse::parse_line(&command) {
                    if let Ok(trap_output) = self.exec_items(&items, &[], session) {
                        output.stdout.extend_from_slice(&trap_output.stdout);
                        output.stderr.extend_from_slice(&trap_output.stderr);
                    }
                }
            }
        }
        session.loop_control = None;
        session.return_requested = None;
        Ok(output)
    }

    fn exec_items(
        &self,
        items: &[ListItem],
        stdin: &[u8],
        session: &mut Session,
    ) -> Result<CommandOutput, ShellError> {
        self.exec_items_cond(items, stdin, session, false)
    }

    fn exec_items_cond(
        &self,
        items: &[ListItem],
        stdin: &[u8],
        session: &mut Session,
        conditional: bool,
    ) -> Result<CommandOutput, ShellError> {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_code = 0;
        let mut should_run = true;

        for (index, item) in items.iter().enumerate() {
            if should_run {
                session.refresh_dynamic_vars();
                if item.op == ListOp::Background {
                    let output = self.exec_background(&item.command, session)?;
                    stdout.extend_from_slice(&output.stdout);
                    stderr.extend_from_slice(&output.stderr);
                    exit_code = output.exit_code;
                    session.last_status = output.exit_code;
                    should_run = true;
                    continue;
                }
                match self.exec_command(&item.command, stdin, session) {
                    Ok(mut output) => {
                        if output.exit_code != 0
                            && !conditional
                            && item.op == ListOp::Sequence
                            && !session.err_trap_running
                        {
                            if let Some(command) = session.traps.get("ERR").cloned() {
                                session.err_trap_running = true;
                                if let Ok(items) = parse::parse_line(&command) {
                                    if let Ok(trap_output) = self.exec_items(&items, &[], session) {
                                        output.stdout.extend_from_slice(&trap_output.stdout);
                                        output.stderr.extend_from_slice(&trap_output.stderr);
                                    }
                                }
                                session.err_trap_running = false;
                            }
                        }
                        stdout.extend_from_slice(&output.stdout);
                        stderr.extend_from_slice(&output.stderr);
                        exit_code = output.exit_code;
                        session.last_status = exit_code;
                        if session.exit_requested.is_some()
                            || session.loop_control.is_some()
                            || session.return_requested.is_some()
                        {
                            break;
                        }
                        if session.errexit
                            && !conditional
                            && exit_code != 0
                            && item.op == ListOp::Sequence
                            && index + 1 < items.len()
                        {
                            break;
                        }
                    }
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
                ListOp::Sequence | ListOp::Background => true,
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

    fn exec_background(
        &self,
        command: &Command,
        session: &mut Session,
    ) -> Result<CommandOutput, ShellError> {
        let Command::Simple(pipeline) = command else {
            return Ok(CommandOutput {
                stdout: Vec::new(),
                stderr: b"background: only simple commands are supported\n".to_vec(),
                exit_code: 2,
            });
        };
        if pipeline.commands.len() != 1 || !pipeline.commands[0].redirects.is_empty() {
            return Ok(CommandOutput {
                stdout: Vec::new(),
                stderr: b"background: pipelines/redirects are not supported yet\n".to_vec(),
                exit_code: 2,
            });
        }
        let sandbox = self
            .sandbox
            .with_cwd(&session.cwd)
            .map_err(|err| ShellError::Redirect(err.to_string()))?;
        let expanded = self.expand_command(&pipeline.commands[0], session, &sandbox)?;
        if expanded.argv.is_empty() {
            return Ok(CommandOutput {
                stdout: Vec::new(),
                stderr: Vec::new(),
                exit_code: 0,
            });
        }
        let name = expanded.argv[0].as_str();
        if is_shell_builtin_name(name)
            || session.functions.contains_key(name)
            || self.resolve(name).is_some()
        {
            return Ok(CommandOutput {
                stdout: Vec::new(),
                stderr: format!("background: {name}: only native commands are supported\n")
                    .into_bytes(),
                exit_code: 2,
            });
        }
        let mut command = self.native_command(&expanded.argv, &sandbox, &session.exports);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
        let child = match command.spawn() {
            Ok(child) => {
                #[cfg(windows)]
                if let Some(job) = &self.job {
                    job.assign(&child);
                }
                child
            }
            Err(err) => {
                return Ok(CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("{name}: {err}\n").into_bytes(),
                    exit_code: 127,
                })
            }
        };
        let id = session.next_job_id;
        session.next_job_id += 1;
        session.jobs.push(Job {
            id,
            command: expanded.argv.join(" "),
            child,
            done: false,
        });
        Ok(CommandOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: 0,
        })
    }

    fn list_jobs(&self, args: &[String], session: &mut Session) -> CommandOutput {
        let pid_only = args.iter().any(|arg| arg == "-p");
        let long = args.iter().any(|arg| arg == "-l");
        let running_only = args.iter().any(|arg| arg == "-r");
        let stopped_only = args.iter().any(|arg| arg == "-s");
        let mut stdout = String::new();
        for job in &mut session.jobs {
            if !job.done {
                if let Ok(Some(_)) = job.child.try_wait() {
                    job.done = true;
                }
            }
            if stopped_only {
                continue;
            }
            if running_only && job.done {
                continue;
            }
            if pid_only {
                stdout.push_str(&format!("{}\n", job.child.id()));
                continue;
            }
            let status = if job.done { "Done" } else { "Running" };
            if long {
                stdout.push_str(&format!(
                    "[{}] {} {status}\t{}\n",
                    job.id,
                    job.child.id(),
                    job.command
                ));
            } else {
                stdout.push_str(&format!("[{}] {status}\t{}\n", job.id, job.command));
            }
        }
        CommandOutput {
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
            exit_code: 0,
        }
    }

    fn wait_jobs(&self, args: &[String], session: &mut Session) -> CommandOutput {
        if args.first().map(String::as_str) == Some("-n") {
            return self.wait_any_job(session);
        }
        let wanted: Option<u32> = args
            .first()
            .and_then(|arg| arg.strip_prefix('%'))
            .and_then(|id| id.parse().ok());
        let wanted_pid: Option<u32> = args.first().and_then(|arg| {
            if arg.starts_with('%') {
                None
            } else {
                arg.parse().ok()
            }
        });
        let mut last_status = 0;
        let mut stdout = String::new();
        let mut found = false;
        let mut index = 0;
        while index < session.jobs.len() {
            let matches = if let Some(id) = wanted {
                session.jobs[index].id == id
            } else if let Some(pid) = wanted_pid {
                session.jobs[index].child.id() == pid
            } else {
                true
            };
            if !matches {
                index += 1;
                continue;
            }
            found = true;
            let mut job = session.jobs.remove(index);
            match job.child.wait() {
                Ok(status) => {
                    last_status = status.code().unwrap_or(1).max(0) as u32;
                    stdout.push_str(&format!("[{}] Done\t{}\n", job.id, job.command));
                }
                Err(err) => {
                    last_status = 1;
                    stdout.push_str(&format!("wait: {}: {err}\n", job.id));
                }
            }
            if wanted.is_some() || wanted_pid.is_some() {
                break;
            }
        }
        if let Some(id) = wanted {
            if !found {
                return CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("wait: %{id}: no such job\n").into_bytes(),
                    exit_code: 127,
                };
            }
        }
        if let Some(pid) = wanted_pid {
            if !found {
                return CommandOutput {
                    stdout: Vec::new(),
                    stderr: format!("wait: {pid}: not a child of this shell\n").into_bytes(),
                    exit_code: 127,
                };
            }
        }
        CommandOutput {
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
            exit_code: last_status,
        }
    }

    fn type_builtin(&self, args: &[String], session: &mut Session) -> CommandOutput {
        let short = args.first().map(String::as_str) == Some("-t");
        let mut stdout = String::new();
        let mut stderr = Vec::new();
        let mut status = 0;
        for name in args.iter().filter(|arg| arg.as_str() != "-t") {
            let kind = if is_shell_builtin_name(name) {
                Some("builtin")
            } else if session.functions.contains_key(name) {
                Some("function")
            } else if self.resolve(name).is_some() || Self::resolve_native(name).is_some() {
                Some("file")
            } else {
                None
            };
            match kind {
                Some(kind) if short => stdout.push_str(&format!("{kind}\n")),
                Some(kind) => {
                    let detail = if kind == "file" {
                        self.resolve(name)
                            .map(|path| path.display().to_string())
                            .or_else(|| {
                                Self::resolve_native(name)
                                    .map(|(path, _)| path.display().to_string())
                            })
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };
                    if detail.is_empty() {
                        stdout.push_str(&format!("{name} is a {kind}\n"));
                    } else {
                        stdout.push_str(&format!("{name} is {detail}\n"));
                    }
                }
                None => {
                    stderr.extend_from_slice(format!("type: {name}: not found\n").as_bytes());
                    status = 1;
                }
            }
        }
        CommandOutput {
            stdout: stdout.into_bytes(),
            stderr,
            exit_code: status,
        }
    }

    fn command_builtin(&self, args: &[String], session: &mut Session) -> CommandOutput {
        if args.first().map(String::as_str) != Some("-v") {
            return CommandOutput {
                stdout: Vec::new(),
                stderr: b"command: only -v is supported\n".to_vec(),
                exit_code: 2,
            };
        }
        let mut stdout = String::new();
        let mut status = 0;
        for name in &args[1..] {
            if is_shell_builtin_name(name) || session.functions.contains_key(name) {
                stdout.push_str(&format!("{name}\n"));
            } else if let Some(path) = self.resolve(name) {
                stdout.push_str(&format!("{}\n", path.display()));
            } else if let Some((path, _)) = Self::resolve_native(name) {
                stdout.push_str(&format!("{}\n", path.display()));
            } else {
                status = 1;
            }
        }
        CommandOutput {
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
            exit_code: status,
        }
    }

    fn disown_builtin(&self, args: &[String], session: &mut Session) -> CommandOutput {
        if args.is_empty() {
            session.jobs.clear();
            return CommandOutput {
                stdout: Vec::new(),
                stderr: Vec::new(),
                exit_code: 0,
            };
        }
        let mut status = 0;
        for arg in args {
            let Some(id) = arg.strip_prefix('%').and_then(|id| id.parse::<u32>().ok()) else {
                status = 1;
                continue;
            };
            if let Some(index) = session.jobs.iter().position(|job| job.id == id) {
                session.jobs.remove(index);
            } else {
                status = 1;
            }
        }
        CommandOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: status,
        }
    }

    fn kill_builtin(&self, args: &[String], session: &mut Session) -> CommandOutput {
        let mut targets: Vec<&str> = Vec::new();
        for arg in args {
            if arg == "-l" {
                return CommandOutput {
                    stdout: b"HUP INT QUIT KILL TERM\n".to_vec(),
                    stderr: Vec::new(),
                    exit_code: 0,
                };
            }
            if arg.starts_with('-') {
                continue;
            }
            targets.push(arg);
        }
        if targets.is_empty() {
            return CommandOutput {
                stdout: Vec::new(),
                stderr: b"kill: usage: kill [-SIGNAL] %job | pid\n".to_vec(),
                exit_code: 2,
            };
        }
        let mut status = 0;
        for target in targets {
            let job = if let Some(id) = target.strip_prefix('%') {
                id.parse::<u32>()
                    .ok()
                    .and_then(|id| session.jobs.iter_mut().find(|job| job.id == id))
            } else {
                target
                    .parse::<u32>()
                    .ok()
                    .and_then(|pid| session.jobs.iter_mut().find(|job| job.child.id() == pid))
            };
            match job {
                Some(job) => {
                    if job.child.kill().is_ok() {
                        job.done = true;
                    } else {
                        status = 1;
                    }
                }
                None => {
                    status = 1;
                }
            }
        }
        CommandOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: status,
        }
    }

    fn wait_any_job(&self, session: &mut Session) -> CommandOutput {
        loop {
            if crate::interrupt::take() {
                return CommandOutput {
                    stdout: Vec::new(),
                    stderr: b"wait: interrupted\n".to_vec(),
                    exit_code: 130,
                };
            }
            if session.jobs.is_empty() {
                return CommandOutput {
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    exit_code: 0,
                };
            }
            for index in 0..session.jobs.len() {
                match session.jobs[index].child.try_wait() {
                    Ok(Some(status)) => {
                        let job = session.jobs.remove(index);
                        return CommandOutput {
                            stdout: format!("[{}] Done\t{}\n", job.id, job.command).into_bytes(),
                            stderr: Vec::new(),
                            exit_code: status.code().unwrap_or(1).max(0) as u32,
                        };
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let job = session.jobs.remove(index);
                        return CommandOutput {
                            stdout: Vec::new(),
                            stderr: format!("wait: {}: {err}\n", job.id).into_bytes(),
                            exit_code: 1,
                        };
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn exec_command(
        &self,
        command: &Command,
        stdin: &[u8],
        session: &mut Session,
    ) -> Result<CommandOutput, ShellError> {
        match command {
            Command::Simple(pipeline) => self.exec_pipeline(pipeline, stdin, session),
            Command::If {
                condition,
                then_body,
                else_body,
            } => {
                let mut result = empty_output();
                let cond = self.exec_items_cond(condition, stdin, session, true)?;
                let take_then = cond.exit_code == 0;
                merge_output(&mut result, cond);
                let branch = if take_then { then_body } else { else_body };
                if branch.is_empty() {
                    result.exit_code = 0;
                } else {
                    let body = self.exec_items(branch, stdin, session)?;
                    merge_output(&mut result, body);
                }
                if let Some(code) = session.exit_requested {
                    result.exit_code = code;
                }
                Ok(result)
            }
            Command::While {
                condition,
                body,
                until,
            } => {
                let mut result = empty_output();
                let mut iterations = 0usize;
                let mut last_body_status = 0;
                let mut limited = false;
                loop {
                    let cond = self.exec_items_cond(condition, stdin, session, true)?;
                    let status = cond.exit_code;
                    merge_output(&mut result, cond);
                    let keep_going = if *until { status != 0 } else { status == 0 };
                    if !keep_going {
                        break;
                    }
                    iterations += 1;
                    if iterations > 10_000 {
                        result
                            .stderr
                            .extend_from_slice(b"wasm-shell: loop iteration limit reached\n");
                        result.exit_code = 1;
                        limited = true;
                        break;
                    }
                    let body = self.exec_items(body, stdin, session)?;
                    last_body_status = body.exit_code;
                    merge_output(&mut result, body);
                    if session.exit_requested.is_some() {
                        break;
                    }
                    match session.loop_control.take() {
                        Some(LoopControl::Break) => break,
                        Some(LoopControl::Continue) | None => {}
                    }
                }
                if !limited {
                    result.exit_code = last_body_status;
                }
                Ok(result)
            }
            Command::For { var, words, body } => {
                let sandbox = self
                    .sandbox
                    .with_cwd(&session.cwd)
                    .map_err(|err| ShellError::Redirect(err.to_string()))?;
                let mut result = empty_output();
                let mut break_outer = false;
                for raw in words {
                    let fields = self.expand_fields(raw, session)?;
                    let values = self.glob_fields(
                        raw,
                        fields,
                        &sandbox,
                        session.nullglob,
                        session.dotglob,
                        session.failglob,
                    )?;
                    for value in values {
                        session.vars.set(var.clone(), value);
                        let out = self.exec_items(body, stdin, session)?;
                        merge_output(&mut result, out);
                        if session.exit_requested.is_some() {
                            break;
                        }
                        match session.loop_control.take() {
                            Some(LoopControl::Break) => {
                                break_outer = true;
                                break;
                            }
                            Some(LoopControl::Continue) | None => {}
                        }
                    }
                    if session.exit_requested.is_some() || break_outer {
                        break;
                    }
                }
                Ok(result)
            }
            Command::Function { name, body } => {
                session.functions.insert(name.clone(), body.clone());
                Ok(empty_output())
            }
            Command::Case { word, arms } => {
                let subject = self.expand(word, session)?;
                let mut result = empty_output();
                for arm in arms {
                    let mut matched = false;
                    for pattern in &arm.patterns {
                        let pattern = self.expand(pattern, session)?;
                        if crate::match_component(&pattern, &subject) {
                            matched = true;
                            break;
                        }
                    }
                    if matched {
                        let out = self.exec_items(&arm.body, stdin, session)?;
                        merge_output(&mut result, out);
                        break;
                    }
                }
                Ok(result)
            }
        }
    }
}

fn empty_output() -> CommandOutput {
    CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: 0,
    }
}

fn merge_output(into: &mut CommandOutput, next: CommandOutput) {
    into.stdout.extend_from_slice(&next.stdout);
    into.stderr.extend_from_slice(&next.stderr);
    into.exit_code = next.exit_code;
}

fn builtin(
    name: &str,
    argv: &[String],
    sandbox: &Sandbox,
) -> Option<Result<CommandOutput, ShellError>> {
    match name {
        "true" => Some(Ok(exit_output(0))),
        "false" => Some(Ok(exit_output(1))),
        "test" | "[" => Some(Ok(test_builtin(argv, sandbox))),
        "exit" => {
            let code = argv
                .get(1)
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0);
            Some(Err(ShellError::Exit(code)))
        }
        _ => None,
    }
}

fn exit_output(code: u32) -> CommandOutput {
    CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: code,
    }
}

fn test_builtin(argv: &[String], sandbox: &Sandbox) -> CommandOutput {
    let mut args: Vec<&str> = argv.iter().skip(1).map(String::as_str).collect();
    if argv[0] == "[" {
        match args.pop() {
            Some("]") => {}
            _ => return test_error("missing ']'"),
        }
    }

    let mut negate = false;
    if args.first() == Some(&"!") {
        negate = true;
        args.remove(0);
    }

    let value = match args.len() {
        0 => false,
        1 => !args[0].is_empty(),
        2 => match args[0] {
            "-e" => sandbox.resolve_host(args[1], false).is_ok(),
            "-f" | "-d" => sandbox
                .resolve_host(args[1], false)
                .ok()
                .and_then(|path| std::fs::metadata(path).ok())
                .is_some_and(|meta| {
                    if args[0] == "-f" {
                        meta.is_file()
                    } else {
                        meta.is_dir()
                    }
                }),
            "-z" => args[1].is_empty(),
            "-n" => !args[1].is_empty(),
            _ => return test_error(&format!("unknown unary operator {}", args[0])),
        },
        3 => match args[1] {
            "=" | "==" => args[0] == args[2],
            "!=" => args[0] != args[2],
            "<" => args[0] < args[2],
            ">" => args[0] > args[2],
            "-eq" | "-ne" | "-lt" | "-le" | "-gt" | "-ge" => {
                let left = match args[0].parse::<i64>() {
                    Ok(value) => value,
                    Err(_) => return test_error(&format!("integer expected: {}", args[0])),
                };
                let right = match args[2].parse::<i64>() {
                    Ok(value) => value,
                    Err(_) => return test_error(&format!("integer expected: {}", args[2])),
                };
                match args[1] {
                    "-eq" => left == right,
                    "-ne" => left != right,
                    "-lt" => left < right,
                    "-le" => left <= right,
                    "-gt" => left > right,
                    _ => left >= right,
                }
            }
            _ => return test_error(&format!("unknown binary operator {}", args[1])),
        },
        _ => return test_error("too many arguments"),
    };

    exit_output(if value != negate { 0 } else { 1 })
}

fn test_error(message: &str) -> CommandOutput {
    CommandOutput {
        stdout: Vec::new(),
        stderr: format!("test: {message}\n").into_bytes(),
        exit_code: 2,
    }
}

fn normalize_cwd(cwd: &str, target: &str) -> String {
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        cwd.split('/').filter(|part| !part.is_empty()).collect()
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}
#[cfg(windows)]
fn resolve_native_in(name: &str, path: &std::ffi::OsStr, pathext: &str) -> Option<(PathBuf, bool)> {
    let needs_cmd = |path: &Path| {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| {
                let ext = ext.to_ascii_lowercase();
                ext == "cmd" || ext == "bat"
            })
            .unwrap_or(false)
    };

    let direct = Path::new(name);
    if direct.components().count() > 1 || direct.is_absolute() {
        return direct
            .is_file()
            .then(|| (direct.to_path_buf(), needs_cmd(direct)));
    }

    let mut extensions: Vec<String> = pathext
        .split(';')
        .filter(|ext| !ext.is_empty())
        .map(str::to_string)
        .collect();
    if !extensions
        .iter()
        .any(|ext| ext.eq_ignore_ascii_case(".ps1"))
    {
        extensions.push(".PS1".to_string());
    }
    for dir in std::env::split_paths(path) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some((candidate.clone(), needs_cmd(&candidate)));
        }
        for ext in &extensions {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some((candidate.clone(), needs_cmd(&candidate)));
            }
        }
    }
    None
}

fn quote_cmd_arg(value: &str) -> String {
    if value.is_empty() {
        return "\"\"".to_string();
    }
    if value
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '"' | '&' | '|' | '<' | '>' | '^'))
    {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_string()
    }
}
fn is_shell_builtin_name(name: &str) -> bool {
    matches!(
        name,
        "true"
            | "false"
            | "test"
            | "["
            | "[["
            | "exit"
            | "cd"
            | "pwd"
            | "export"
            | "set"
            | "unset"
            | "shopt"
            | "read"
            | "source"
            | "."
            | "trap"
            | "printf"
            | "jobs"
            | "wait"
            | "kill"
            | "disown"
            | "fg"
            | "bg"
            | "coproc"
            | "suspend"
            | "shift"
            | "local"
            | "break"
            | "continue"
            | "return"
            | "alias"
            | "type"
            | "command"
            | "builtin"
            | "hash"
            | "umask"
    )
}

fn wait_native(
    mut child: Child,
    label: &str,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>, bool), ShellError> {
    use std::io::Read;

    let mut stdout = child.stdout.take().expect("stdout pipe");
    let mut stderr = child.stderr.take().expect("stderr pipe");
    let stdout_thread = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let mut interrupted = false;
    let status = loop {
        if crate::interrupt::take() {
            interrupted = true;
            let _ = child.kill();
            break child
                .wait()
                .map_err(|err| ShellError::Expansion(format!("{label}: waiting: {err}")))?;
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|err| ShellError::Expansion(format!("{label}: waiting: {err}")))?
        {
            break status;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    Ok((
        status,
        stdout_thread.join().unwrap_or_default(),
        stderr_thread.join().unwrap_or_default(),
        interrupted,
    ))
}

fn set_shell_var(vars: &mut Vars, name: &str, value: &str) {
    if let Some(base) = name.strip_suffix('+') {
        let existing = vars.get(base).unwrap_or("").to_string();
        if value.starts_with('(') && value.ends_with(')') {
            let mut items: Vec<String> = existing.split_whitespace().map(str::to_string).collect();
            let start = vars
                .get(&format!("{base}[#]"))
                .and_then(|count| count.parse::<usize>().ok())
                .unwrap_or(0);
            let new_items: Vec<&str> = value[1..value.len() - 1].split_whitespace().collect();
            for (offset, item) in new_items.iter().enumerate() {
                vars.set(format!("{base}[{}]", start + offset), *item);
                items.push((*item).to_string());
            }
            vars.set(base, items.first().cloned().unwrap_or_default());
            vars.set(format!("{base}[#]"), items.len().to_string());
            vars.set(format!("{base}[@]"), items.join(" "));
            vars.set(format!("{base}[*]"), items.join(" "));
        } else {
            vars.set(base, format!("{existing}{value}"));
        }
        return;
    }
    if value.starts_with('(') && value.ends_with(')') {
        let items: Vec<&str> = value[1..value.len() - 1].split_whitespace().collect();
        for (index, item) in items.iter().enumerate() {
            vars.set(format!("{name}[{index}]"), *item);
        }
        vars.set(name, items.first().copied().unwrap_or(""));
        vars.set(format!("{name}[#]"), items.len().to_string());
        vars.set(format!("{name}[@]"), items.join(" "));
        vars.set(format!("{name}[*]"), items.join(" "));
    } else {
        vars.set(name, value);
    }
}

fn printf_builtin(argv: &[String], session: &mut Session) -> CommandOutput {
    let mut index = 1;
    let mut target: Option<&str> = None;
    if argv.get(1).map(String::as_str) == Some("-v") {
        let Some(name) = argv.get(2) else {
            return CommandOutput {
                stdout: Vec::new(),
                stderr: b"printf: -v requires a variable name\n".to_vec(),
                exit_code: 2,
            };
        };
        target = Some(name);
        index = 3;
    }
    let Some(format) = argv.get(index) else {
        return CommandOutput {
            stdout: Vec::new(),
            stderr: b"printf: usage: printf format [arguments]\n".to_vec(),
            exit_code: 2,
        };
    };
    let args = &argv[index + 1..];
    let mut out = String::new();
    let mut arg_index = 0;
    loop {
        let mut consumed = false;
        let mut chars = format.chars().peekable();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('a') => out.push('\x07'),
                    Some('b') => out.push('\x08'),
                    Some('f') => out.push('\x0c'),
                    Some('v') => out.push('\x0b'),
                    Some('\\') => out.push('\\'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                },
                '%' => {
                    let mut spec = String::new();
                    while let Some(&next) = chars.peek() {
                        if next == '%' || next.is_ascii_alphabetic() {
                            break;
                        }
                        spec.push(next);
                        chars.next();
                    }
                    let conv = chars.next().unwrap_or('%');
                    if conv == '%' {
                        out.push('%');
                        continue;
                    }
                    consumed = true;
                    let arg = args.get(arg_index).cloned().unwrap_or_default();
                    arg_index += 1;
                    let start = out.len();
                    let mut float = false;
                    match conv {
                        's' => out.push_str(&arg),
                        'c' => out.extend(arg.chars().take(1)),
                        'd' | 'i' => {
                            let value = arg.parse::<i64>().unwrap_or(0);
                            out.push_str(&value.to_string());
                        }
                        'u' => {
                            let value = arg.parse::<u64>().unwrap_or(0);
                            out.push_str(&value.to_string());
                        }
                        'x' => {
                            let value = arg.parse::<u64>().unwrap_or(0);
                            out.push_str(&format!("{value:x}"));
                        }
                        'X' => {
                            let value = arg.parse::<u64>().unwrap_or(0);
                            out.push_str(&format!("{value:X}"));
                        }
                        'o' => {
                            let value = arg.parse::<u64>().unwrap_or(0);
                            out.push_str(&format!("{value:o}"));
                        }
                        'f' | 'e' | 'E' => {
                            float = true;
                            let value = arg.parse::<f64>().unwrap_or(0.0);
                            let precision = spec
                                .split_once('.')
                                .and_then(|(_, precision)| precision.parse::<usize>().ok())
                                .unwrap_or(6);
                            let text = match conv {
                                'e' => format!("{value:.precision$e}"),
                                'E' => format!("{value:.precision$E}"),
                                _ => format!("{value:.precision$}"),
                            };
                            out.push_str(&text);
                        }
                        'q' => out.push_str(&shell_quote(&arg)),
                        'b' => {
                            let mut esc = arg.chars();
                            while let Some(ch) = esc.next() {
                                if ch == '\\' {
                                    match esc.next() {
                                        Some('n') => out.push('\n'),
                                        Some('t') => out.push('\t'),
                                        Some(other) => out.push(other),
                                        None => out.push('\\'),
                                    }
                                } else {
                                    out.push(ch);
                                }
                            }
                        }
                        other => {
                            out.push('%');
                            out.push_str(&spec);
                            out.push(other);
                        }
                    }
                    let value = out.split_off(start);
                    let width_spec = if float {
                        spec.split_once('.')
                            .map(|(width, _)| width)
                            .unwrap_or(&spec)
                    } else {
                        &spec
                    };
                    out.push_str(&apply_printf_spec(&value, width_spec));
                }
                other => out.push(other),
            }
        }
        if !consumed || arg_index >= args.len() {
            break;
        }
    }
    if let Some(name) = target {
        session.vars.set(name.to_string(), out);
        return CommandOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: 0,
        };
    }
    CommandOutput {
        stdout: out.into_bytes(),
        stderr: Vec::new(),
        exit_code: 0,
    }
}

fn shell_quote(value: &str) -> String {
    if value.is_empty() {
        return "''".to_string();
    }
    if value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || "_-./:".contains(ch))
    {
        return value.to_string();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn apply_printf_spec(value: &str, spec: &str) -> String {
    let mut rest = spec;
    let left = rest.starts_with('-');
    if left {
        rest = &rest[1..];
    }
    let zero = !left && rest.starts_with('0');
    if zero {
        rest = &rest[1..];
    }
    let (width_text, precision_text) = match rest.split_once('.') {
        Some((width, precision)) => (width, Some(precision)),
        None => (rest, None),
    };
    let width = width_text.parse::<usize>().unwrap_or(0);
    let precision = precision_text.and_then(|value| value.parse::<usize>().ok());
    let mut value = value.to_string();
    if let Some(precision) = precision {
        value = value.chars().take(precision).collect();
    }
    let length = value.chars().count();
    if length >= width {
        return value;
    }
    let padding = width - length;
    if left {
        format!("{value}{}", " ".repeat(padding))
    } else if zero {
        format!("{}{value}", "0".repeat(padding))
    } else {
        format!("{}{value}", " ".repeat(padding))
    }
}

fn trap_builtin(argv: &[String], session: &mut Session) -> CommandOutput {
    if argv.get(1).map(String::as_str) == Some("-l") {
        return CommandOutput {
            stdout: b"HUP INT QUIT KILL TERM\n".to_vec(),
            stderr: Vec::new(),
            exit_code: 0,
        };
    }
    if argv.get(1).map(String::as_str) == Some("-p") {
        let filter = argv.get(2).map(|value| value.to_ascii_uppercase());
        let mut stdout = String::new();
        for (signal, command) in &session.traps {
            if filter
                .as_ref()
                .map(|filter| filter == signal)
                .unwrap_or(true)
            {
                stdout.push_str(&format!("trap -- '{command}' {signal}\n"));
            }
        }
        return CommandOutput {
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
            exit_code: 0,
        };
    }
    if argv.len() == 1 {
        let mut stdout = String::new();
        for (signal, command) in &session.traps {
            stdout.push_str(&format!("trap -- '{command}' {signal}\n"));
        }
        return CommandOutput {
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
            exit_code: 0,
        };
    }
    let signal = argv
        .last()
        .map(|value| value.to_ascii_uppercase())
        .unwrap_or_default();
    if argv.get(1).map(String::as_str) == Some("-") {
        session.traps.remove(&signal);
        return CommandOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
            exit_code: 0,
        };
    }
    if argv.len() < 3 {
        return CommandOutput {
            stdout: Vec::new(),
            stderr: b"trap: usage: trap COMMAND SIGNAL\n".to_vec(),
            exit_code: 2,
        };
    }
    session.traps.insert(signal, argv[1].clone());
    CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: 0,
    }
}

fn shopt_builtin(args: &[String], session: &mut Session) -> CommandOutput {
    let mut enable = None;
    let mut query_only = false;
    let mut names: Vec<&str> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "-s" => enable = Some(true),
            "-u" => enable = Some(false),
            "-q" => query_only = true,
            other => names.push(other),
        }
    }
    if names.is_empty() && !query_only {
        return CommandOutput {
            stdout: format!(
                "dotglob\t{}\nfailglob\t{}\nnullglob\t{}\n",
                if session.dotglob { "on" } else { "off" },
                if session.failglob { "on" } else { "off" },
                if session.nullglob { "on" } else { "off" }
            )
            .into_bytes(),
            stderr: Vec::new(),
            exit_code: 0,
        };
    }
    let mut status = 0;
    for name in names {
        let slot = match name {
            "nullglob" => &mut session.nullglob,
            "dotglob" => &mut session.dotglob,
            "failglob" => &mut session.failglob,
            _ => {
                status = 1;
                continue;
            }
        };
        match enable {
            Some(value) => *slot = value,
            None if !*slot => status = 1,
            None => {}
        }
    }
    CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: status,
    }
}

fn unset_builtin(args: &[String], session: &mut Session) -> CommandOutput {
    let mut functions = false;
    for arg in args {
        match arg.as_str() {
            "-f" => {
                functions = true;
                continue;
            }
            "-v" => {
                functions = false;
                continue;
            }
            _ => {}
        }
        if functions {
            session.functions.remove(arg);
        } else {
            session.vars.remove(arg);
            session.exports.remove(arg);
        }
    }
    CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: 0,
    }
}

fn local_builtin(args: &[String], session: &mut Session) -> CommandOutput {
    if session.function_depth == 0 {
        return CommandOutput {
            stdout: Vec::new(),
            stderr: b"local: can only be used in a function\n".to_vec(),
            exit_code: 1,
        };
    }
    for arg in args {
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (arg.as_str(), Some(String::new())),
        };
        if let Some(frame) = session.local_frames.last_mut() {
            if !frame.contains_key(name) {
                frame.insert(name.to_string(), session.vars.get(name).map(str::to_string));
            }
        }
        session
            .vars
            .set(name.to_string(), value.unwrap_or_default());
    }
    CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: 0,
    }
}

fn shift_builtin(args: &[String], session: &mut Session) -> CommandOutput {
    let count = args
        .first()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1);
    let available = (1..=9)
        .take_while(|index| session.vars.get(&index.to_string()).is_some())
        .count();
    if available == 0 || count > available {
        return CommandOutput {
            stdout: Vec::new(),
            stderr: b"shift: not enough positional parameters\n".to_vec(),
            exit_code: 1,
        };
    }
    for index in 1..=9 {
        let source = index + count;
        if source <= 9 {
            match session.vars.get(&source.to_string()).map(str::to_string) {
                Some(value) => session.vars.set(index.to_string(), value),
                None => {
                    session.vars.remove(&index.to_string());
                }
            }
        } else {
            session.vars.remove(&index.to_string());
        }
    }
    CommandOutput {
        stdout: Vec::new(),
        stderr: Vec::new(),
        exit_code: 0,
    }
}

fn read_builtin(argv: &[String], input: &mut Vec<u8>, session: &mut Session) -> CommandOutput {
    let mut names: Vec<&str> = Vec::new();
    let mut prompt: Option<&str> = None;
    let mut count: Option<usize> = None;
    let mut index = 1;
    while index < argv.len() {
        match argv[index].as_str() {
            "-r" | "-s" => {}
            "-t" => {
                return CommandOutput {
                    stdout: Vec::new(),
                    stderr: b"read: -t is not supported\n".to_vec(),
                    exit_code: 2,
                };
            }
            "-p" => {
                index += 1;
                let Some(value) = argv.get(index) else {
                    return CommandOutput {
                        stdout: Vec::new(),
                        stderr: b"read: -p requires an argument\n".to_vec(),
                        exit_code: 2,
                    };
                };
                prompt = Some(value);
            }
            "-n" => {
                index += 1;
                let Some(value) = argv.get(index) else {
                    return CommandOutput {
                        stdout: Vec::new(),
                        stderr: b"read: -n requires an argument\n".to_vec(),
                        exit_code: 2,
                    };
                };
                count = value.parse::<usize>().ok();
            }
            other => names.push(other),
        }
        index += 1;
    }
    if names.is_empty() {
        names.push("REPLY");
    }

    let (line, had_newline) = if let Some(count) = count {
        let take = count.min(input.len());
        let line = input[..take].to_vec();
        input.drain(..take);
        (line, take == count)
    } else {
        let newline = input.iter().position(|byte| *byte == b'\n');
        match newline {
            Some(index) => {
                let line = input[..index].to_vec();
                input.drain(..=index);
                (line, true)
            }
            None => (std::mem::take(input), false),
        }
    };
    let mut text = String::from_utf8_lossy(&line).to_string();
    if text.ends_with('\r') {
        text.pop();
    }
    let fields: Vec<&str> = text.split_whitespace().collect();
    for (index, name) in names.iter().enumerate() {
        let value = fields.get(index).copied().unwrap_or("");
        session.vars.set(*name, value);
    }
    let mut stderr = Vec::new();
    if let Some(prompt) = prompt {
        stderr.extend_from_slice(prompt.as_bytes());
    }
    if !had_newline {
        stderr.extend_from_slice(b"read: unexpected end of file\n");
    }
    CommandOutput {
        stdout: Vec::new(),
        stderr,
        exit_code: if had_newline { 0 } else { 1 },
    }
}
