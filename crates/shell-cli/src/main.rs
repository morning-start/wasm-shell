use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use rustyline::completion::Completer;
use rustyline::highlight::Highlighter;
use rustyline::hint::Hinter;
use rustyline::validate::Validator;
use rustyline::{Editor, Helper};
use shell_core::{Access, Mount, Registry, Sandbox, Session, Vars};

enum Mode {
    /// Legacy: run one component directly.
    Component { path: String, args: Vec<String> },
    /// Parse a line and dispatch it through the module registry.
    Command(String),
    /// Run a script file with positional arguments.
    Script { path: PathBuf, args: Vec<String> },
    /// Interactive REPL.
    Repl,
    /// List registered commands.
    List,
    /// Advertise the capability modules as agent tools.
    AgentList,
    /// Call one capability module the way an agent host would.
    AgentCall { tool: String, input: String },
    /// Serve MCP over stdio: `initialize`, `tools/list`, `tools/call`.
    Mcp,
    /// Install a component into the modules directory after checking its digest.
    Install {
        source: PathBuf,
        name: String,
        digest: String,
    },
}

struct Cli {
    modules: PathBuf,
    root: PathBuf,
    root_writable: bool,
    allow: Vec<Mount>,
    env: Vec<(String, String)>,
    sandbox: bool,
    job_memory_mb: Option<u64>,
    job_processes: Option<u32>,
    job_cpu_percent: Option<u32>,
    mode: Mode,
}

fn main() -> ExitCode {
    match parse_args().and_then(run) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("wasm-shell: {err:#}");
            ExitCode::from(2)
        }
    }
}

fn parse_args() -> Result<Cli> {
    let mut argv = std::env::args().skip(1).peekable();
    let mut modules = PathBuf::from("modules");
    let mut root = PathBuf::from(".");
    let mut root_writable = false;
    let mut allow: Vec<Mount> = Vec::new();
    let mut env: Vec<(String, String)> = Vec::new();
    let mut sandbox = false;
    let mut job_memory_mb = None;
    let mut job_processes = None;
    let mut job_cpu_percent = None;
    let mut mode = None;

    while let Some(arg) = argv.next() {
        // A component path switches to legacy single-module mode; everything
        // after it belongs to the module's argv.
        if mode.is_none() && arg.ends_with(".sh") {
            mode = Some(Mode::Script {
                path: PathBuf::from(arg),
                args: argv.by_ref().collect(),
            });
            continue;
        }

        if mode.is_none() && arg.ends_with(".wasm") {
            mode = Some(Mode::Component {
                path: arg,
                args: argv.by_ref().collect(),
            });
            continue;
        }

        match arg.as_str() {
            "-c" => {
                let line = argv.next().context("-c requires a command line")?;
                mode = Some(Mode::Command(line));
            }
            "-m" | "--modules" => {
                modules = PathBuf::from(argv.next().context("-m requires a directory")?);
            }
            "--root" => {
                root = PathBuf::from(argv.next().context("--root requires a directory")?);
            }
            "--write" => root_writable = true,
            "--sandbox" => sandbox = true,
            "--job-memory-mb" => {
                job_memory_mb = Some(
                    argv.next()
                        .context("--job-memory-mb requires a number")?
                        .parse()
                        .context("--job-memory-mb must be a number")?,
                );
            }
            "--job-processes" => {
                job_processes = Some(
                    argv.next()
                        .context("--job-processes requires a number")?
                        .parse()
                        .context("--job-processes must be a number")?,
                );
            }
            "--job-cpu-percent" => {
                job_cpu_percent = Some(
                    argv.next()
                        .context("--job-cpu-percent requires a number")?
                        .parse()
                        .context("--job-cpu-percent must be a number")?,
                );
            }
            "--allow-dir" => {
                let spec = argv.next().context("--allow-dir requires a spec")?;
                allow.push(parse_allow_dir(&spec)?);
            }
            "--env" => {
                let spec = argv.next().context("--env requires NAME or NAME=VALUE")?;
                match spec.split_once('=') {
                    Some((name, value)) => env.push((name.to_string(), value.to_string())),
                    None => {
                        if let Ok(value) = std::env::var(&spec) {
                            env.push((spec, value));
                        }
                    }
                }
            }
            "-l" | "--list" => mode = Some(Mode::List),
            "--mcp" => mode = Some(Mode::Mcp),
            "install" => {
                let source =
                    PathBuf::from(argv.next().context("install requires a component path")?);
                let mut name = None;
                let mut digest = None;
                while let Some(flag) = argv.next() {
                    match flag.as_str() {
                        "--name" => name = argv.next(),
                        "--digest" => digest = argv.next(),
                        other => bail!("install: unknown option {other}"),
                    }
                }
                let name = name.unwrap_or_else(|| shell_core::program_name(&source));
                let digest = digest.context(
                    "install requires --digest sha256:<hex>; a component without a pinned digest is not installable",
                )?;
                mode = Some(Mode::Install {
                    source,
                    name,
                    digest,
                });
            }
            "--agent-list" => mode = Some(Mode::AgentList),
            "--agent-call" => {
                let tool = argv.next().context("--agent-call requires a tool name")?;
                // Read the JSON object from the rest of the line (joined back
                // with single spaces) or, with `-`, from stdin: Windows argv
                // quoting drops the inner quotes a JSON object needs.
                let mut parts: Vec<String> = argv.by_ref().collect();
                let input = if parts.len() == 1 && parts[0] == "-" {
                    let mut buffer = String::new();
                    std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)
                        .context("reading tool input from stdin")?;
                    buffer
                } else if parts.is_empty() {
                    context_missing_input()?
                } else {
                    parts.drain(..).collect::<Vec<_>>().join(" ")
                };
                mode = Some(Mode::AgentCall { tool, input });
            }
            "-i" | "--interactive" => mode = Some(Mode::Repl),
            "-V" | "--version" => {
                println!("wasm-shell {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-h" | "--help" => {
                print_usage();
                std::process::exit(0);
            }
            other => bail!("unknown argument: {other}\n\nrun with -h for usage"),
        }
    }

    let mode = mode.context("no command given\n\nrun with -h for usage")?;
    Ok(Cli {
        modules,
        root,
        root_writable,
        allow,
        env,
        sandbox,
        job_memory_mb,
        job_processes,
        job_cpu_percent,
        mode,
    })
}

fn run(cli: Cli) -> Result<u8> {
    let engine = shell_core::engine()?;
    let mut mounts = vec![Mount {
        host: cli.root.clone(),
        guest: ".".to_string(),
        access: if cli.root_writable {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        },
    }];
    mounts.extend(cli.allow.iter().cloned());
    // Bash scripts expect /tmp. Expose the OS temp directory read-only by
    // default; an explicit --allow-dir ...=/tmp can override it (including :rw).
    if !mounts.iter().any(|mount| mount.guest == "/tmp") {
        mounts.push(Mount {
            host: std::env::temp_dir(),
            guest: "/tmp".to_string(),
            access: Access::ReadOnly,
        });
    }
    let sandbox = Sandbox::new(mounts)?;
    let vars = Vars::from_pairs(cli.env.iter().cloned());
    let job_limits = (cli.job_memory_mb, cli.job_processes, cli.job_cpu_percent);

    // Built up-front: agent calls need the same mounts as the shell.
    let agent_sandbox = sandbox_for_call(&cli)?;

    match cli.mode {
        Mode::Component { path, args } => {
            let output = shell_core::run(&engine, &path, &args, &[], &sandbox)?;
            write_output(&output)?;
            Ok(clamp_exit(output.exit_code))
        }
        Mode::Script { path, args } => {
            let source = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let mut script_vars = vars.clone();
            script_vars.set("0", path.display().to_string());
            for (index, arg) in args.iter().enumerate() {
                script_vars.set((index + 1).to_string(), arg.clone());
            }
            let registry = configure_job(
                Registry::discover(engine, &cli.modules, sandbox)?.allow_native(!cli.sandbox),
                job_limits,
            );
            let mut session = Session::new(&script_vars);
            match registry.run_line_streaming(&source, &[], &mut session) {
                Ok(code) => Ok(clamp_exit(code)),
                Err(shell_core::ShellError::Exit(code)) => Ok(clamp_exit(code)),
                Err(err) => {
                    eprintln!("wasm-shell: {err}");
                    Ok(clamp_exit(err.exit_code() as u32))
                }
            }
        }
        Mode::Repl => {
            let registry = configure_job(
                Registry::discover(engine, &cli.modules, sandbox)?.allow_native(!cli.sandbox),
                job_limits,
            );
            let mut session = Session::new(&vars);
            let mut buffer = String::new();
            let mut commands: Vec<String> = registry.commands().map(str::to_string).collect();
            commands.extend(
                [
                    "cd", "pwd", "export", "unset", "set", "echo", "exit", "source", "read",
                    "trap", "true", "false", "test",
                ]
                .iter()
                .map(|name| name.to_string()),
            );
            let mut editor: Editor<ShellHelper, rustyline::history::DefaultHistory> =
                Editor::new()?;
            let cwd = registry.sandbox().cwd_mount().host.clone();
            let root = registry.sandbox().root_host.clone();
            let variables = session.vars.names().map(str::to_string).collect();
            editor.set_helper(Some(ShellHelper {
                commands,
                cwd,
                root,
                variables,
            }));
            let history = history_path();
            if let Some(path) = &history {
                let _ = editor.load_history(path);
            }

            loop {
                let prompt = if buffer.is_empty() {
                    render_prompt(session.vars.get("PS1").unwrap_or("wasm-shell> "), &session)
                } else {
                    render_prompt(session.vars.get("PS2").unwrap_or("> "), &session)
                };
                let line = match editor.readline(&prompt) {
                    Ok(line) => line,
                    Err(rustyline::error::ReadlineError::Interrupted) => {
                        buffer.clear();
                        continue;
                    }
                    Err(rustyline::error::ReadlineError::Eof) => break,
                    Err(err) => {
                        eprintln!("wasm-shell: {err}");
                        break;
                    }
                };
                let _ = editor.add_history_entry(line.as_str());
                if buffer.is_empty() && (line.trim() == "exit" || line.trim() == "quit") {
                    break;
                }
                if line.trim().is_empty() && buffer.is_empty() {
                    continue;
                }
                buffer.push_str(&line);
                buffer.push('\n');
                if shell_incomplete(&buffer) {
                    continue;
                }

                let source = std::mem::take(&mut buffer);
                match registry.run_line_streaming(&source, &[], &mut session) {
                    Ok(_) => {
                        if let Some(helper) = editor.helper_mut() {
                            if let Ok(sandbox) = registry.sandbox().with_cwd(&session.cwd) {
                                helper.cwd = sandbox.cwd_mount().host.clone();
                            }
                            helper.variables = session.vars.names().map(str::to_string).collect();
                        }
                        if let Some(code) = session.exit_requested {
                            if let Some(path) = &history {
                                let _ = editor.save_history(path);
                            }
                            return Ok(clamp_exit(code));
                        }
                    }
                    Err(err) => eprintln!("wasm-shell: {err}"),
                }
            }
            if let Some(path) = &history {
                let _ = editor.save_history(path);
            }
            Ok(0)
        }
        Mode::List => {
            let registry =
                Registry::discover(engine, &cli.modules, sandbox)?.allow_native(!cli.sandbox);
            for command in registry.commands() {
                println!("{command}");
            }
            Ok(0)
        }
        Mode::AgentList => {
            let tools = shell_core::load_tools(&engine, &cli.modules)?;
            for descriptor in shell_core::list_tools(&engine, &tools) {
                println!(
                    "{{\"name\":\"{}\",\"description\":\"{}\",\"inputSchema\":{}}}",
                    descriptor.name, descriptor.description, descriptor.input_schema
                );
            }
            Ok(0)
        }
        Mode::AgentCall { tool, input } => {
            let tool_set = shell_core::load_tool_set(&engine, &cli.modules)?;
            let mut tools = std::collections::BTreeMap::new();
            for (name, entry) in tool_set {
                tools.insert(name, entry.module);
            }
            let parsed = match shell_core::ToolInput::parse(&input) {
                Ok(parsed) => parsed,
                Err(err) => anyhow::bail!("{err} (input was {:?})", input),
            };
            // Deny-by-default, and the module's declaration only narrows what
            // the session already granted: a sidecar never widens the sandbox.
            let declared = shell_core::Capabilities::load(
                &cli.modules.join(format!("{tool}/{tool}.component.wasm")),
            )?
            .unwrap_or_default();
            let granted = declared.narrow(&agent_sandbox);
            let policy = shell_core::ToolPolicy::deny_all().allow(tool.clone(), granted);
            let outcome = shell_core::call_tool(&engine, &tools, &tool, &parsed, &policy);
            println!("{}", shell_core::outcome_json(&outcome));
            Ok(match outcome {
                shell_core::ToolOutcome::Ok { .. } => 0,
                shell_core::ToolOutcome::Denied(_) => 126,
                shell_core::ToolOutcome::Failed(_) => 70,
            })
        }
        Mode::Install {
            source,
            name,
            digest,
        } => {
            let installed = shell_core::install_component(&source, &cli.modules, &name, &digest)?;
            println!(
                "{{\"installed\":\"{}\",\"path\":\"{}\",\"digest\":\"{}\"}}",
                installed.name,
                installed.path.display(),
                installed.digest
            );
            Ok(0)
        }
        Mode::Mcp => {
            // The MCP client approves nothing by default; --allow-tool is the
            // explicit grant, matching the deny-by-default rule everywhere else.
            let approved = std::env::var("WASM_SHELL_MCP_ALLOW").unwrap_or_default();
            let mut policy = shell_core::ToolPolicy::deny_all();
            for name in approved.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                policy = policy.clone().allow(name, agent_sandbox.clone());
            }
            let server = shell_core::mcp::Server::new(engine, &cli.modules, policy)?;
            let stdin = std::io::stdin();
            let stdout = std::io::stdout();
            server.serve(stdin.lock(), stdout.lock())?;
            Ok(0)
        }
        Mode::Command(line) => {
            let registry =
                Registry::discover(engine, &cli.modules, sandbox)?.allow_native(!cli.sandbox);
            match registry.run_line_with(&line, &[], &vars) {
                Ok(output) => {
                    write_output(&output)?;
                    Ok(clamp_exit(output.exit_code))
                }
                Err(err) => {
                    eprintln!("wasm-shell: {err}");
                    Ok(clamp_exit(err.exit_code() as u32))
                }
            }
        }
    }
}

/// The sandbox an approved agent call may use: the same mounts the shell got,
/// so an approved tool cannot reach further than the calling session.
fn sandbox_for_call(cli: &Cli) -> Result<Sandbox> {
    let mut mounts = vec![Mount {
        host: cli.root.clone(),
        guest: ".".to_string(),
        access: if cli.root_writable {
            Access::ReadWrite
        } else {
            Access::ReadOnly
        },
    }];
    mounts.extend(cli.allow.iter().cloned());
    if !mounts.iter().any(|mount| mount.guest == "/tmp") {
        mounts.push(Mount {
            host: std::env::temp_dir(),
            guest: "/tmp".to_string(),
            access: Access::ReadOnly,
        });
    }
    Sandbox::new(mounts)
}

fn write_output(output: &shell_core::CommandOutput) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&output.stdout)?;
    stdout.flush()?;
    let mut stderr = std::io::stderr().lock();
    stderr.write_all(&output.stderr)?;
    stderr.flush()?;
    Ok(())
}

fn clamp_exit(code: u32) -> u8 {
    code.min(255) as u8
}

fn print_usage() {
    println!(
        "wasm-shell — Bash syntax front-end over Wasm command modules\n\
\n\
USAGE:\n\
  shell-cli -c \"<line>\" [-m <modules-dir>] [--root <dir>]\n\
  shell-cli -l [-m <modules-dir>] [--root <dir>]\n\
  shell-cli <script.sh>\n\
  shell-cli <module.component.wasm> [args...]\n\
\n\
OPTIONS:\n\
  -c <line>          parse and execute one command line\n\
  -m, --modules <d>  modules directory (default: ./modules)\n\
  --root <dir>       sandbox root exposed to modules as \".\" (default: .)\n\
  --write            make the root mount read-write (default: read-only)\n\
  --allow-dir <h>[=<guest>][:rw|:ro]\n\
                     mount an extra directory (repeatable; default /<basename>)\n\
  --env <NAME>[=VALUE]\n\
                     expose one variable to $NAME expansion (repeatable)\n\
  --job-memory-mb <N>
                     Windows Job Object total memory limit
  --job-processes <N>
                     Windows Job Object active-process limit
  --job-cpu-percent <N>
                     Windows Job Object CPU hard cap (0-100)
  -l, --list         list registered commands\n\
  -i, --interactive  start the REPL\n\
  -V, --version      print the version\n\
  -h, --help         show this help"
    );
}

/// Expand the subset of Bash prompt escapes the REPL supports.
///
/// Supported: \u, \h, \w, \W, \$, \n, \\, and $VAR / ${VAR} from the
/// session. Unknown escapes are left as-is.
fn render_prompt(raw: &str, session: &Session) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('u') => out.push_str(session.vars.get("USER").unwrap_or("user")),
                Some('h') => out.push_str(
                    &std::env::var("COMPUTERNAME").unwrap_or_else(|_| "host".to_string()),
                ),
                Some('w') => out.push_str(&session.cwd),
                Some('W') => out.push_str(
                    session
                        .cwd
                        .rsplit('/')
                        .find(|part| !part.is_empty())
                        .unwrap_or("/"),
                ),
                Some('$') => out.push(if session.vars.get("USER").is_some() {
                    '$'
                } else {
                    '#'
                }),
                Some('n') => out.push('\n'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            '$' => {
                let mut name = String::new();
                if chars.peek() == Some(&'{') {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '}' {
                            break;
                        }
                        name.push(next);
                    }
                } else {
                    while let Some(next) = chars.peek() {
                        if next.is_alphanumeric() || *next == '_' {
                            name.push(*next);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                }
                if name.is_empty() {
                    out.push('$');
                } else {
                    out.push_str(session.vars.get(&name).unwrap_or(""));
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn context_missing_input<T>() -> Result<T> {
    anyhow::bail!("--agent-call requires a JSON input object (or - to read stdin)")
}

fn configure_job(registry: Registry, limits: (Option<u64>, Option<u32>, Option<u32>)) -> Registry {
    #[cfg(windows)]
    {
        if limits.0.is_some() || limits.1.is_some() || limits.2.is_some() {
            let job_mb = limits.0.unwrap_or(1024);
            let processes = limits.1.unwrap_or(64);
            let cpu = limits.2.unwrap_or(50).min(100) * 100;
            return registry.with_job_limits(
                job_mb.saturating_mul(1024 * 1024) / 2,
                job_mb.saturating_mul(1024 * 1024),
                processes,
                cpu,
            );
        }
    }
    let _ = limits;
    registry
}

fn parse_allow_dir(spec: &str) -> Result<Mount> {
    let (body, access) = if let Some(body) = spec.strip_suffix(":rw") {
        (body, Access::ReadWrite)
    } else if let Some(body) = spec.strip_suffix(":ro") {
        (body, Access::ReadOnly)
    } else {
        (spec, Access::ReadOnly)
    };

    let (host, guest) = match body.split_once('=') {
        Some((host, guest)) => (host.to_string(), guest.to_string()),
        None => {
            let host = body.to_string();
            let name = PathBuf::from(&host)
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| name.to_string())
                .filter(|name| !name.is_empty())
                .with_context(|| {
                    format!("cannot derive guest name from {host}; use host=/guest")
                })?;
            (host, format!("/{name}"))
        }
    };

    if guest != "." && !guest.starts_with('/') {
        bail!("guest path must be \".\" or start with '/': {guest}");
    }
    Ok(Mount {
        host: PathBuf::from(host),
        guest,
        access,
    })
}

fn shell_incomplete(source: &str) -> bool {
    let mut depth: i32 = 0;
    for raw in source.split_whitespace() {
        let token = raw.trim_matches(|c: char| "();".contains(c));
        match token {
            "if" | "for" | "while" | "until" | "case" => depth += 1,
            "fi" | "done" | "esac" => depth -= 1,
            _ => {}
        }
    }
    let trimmed = source.trim_end();
    depth > 0
        || trimmed.ends_with('\\')
        || trimmed.ends_with('|')
        || trimmed.ends_with("&&")
        || trimmed.ends_with("||")
}

#[cfg(test)]
mod tests {
    use super::{render_prompt, shell_incomplete};
    use shell_core::{Session, Vars};

    #[test]
    fn expands_prompt_escapes() {
        let mut session =
            Session::new(&Vars::from_pairs([("USER", "ada"), ("PROJ", "wasm-shell")]));
        session.cwd = "/a/b".to_string();
        assert_eq!(render_prompt("\\u@\\W$ ", &session), "ada@b$ ");
        assert_eq!(render_prompt("\\w> ", &session), "/a/b> ");
        assert_eq!(render_prompt("$PROJ/${USER} ", &session), "wasm-shell/ada ");
        assert_eq!(render_prompt("${MISSING}x ", &session), "x ");
        assert_eq!(render_prompt("100% ", &session), "100% ");
    }

    #[test]
    fn detects_incomplete_blocks() {
        assert!(shell_incomplete("if true; then\n"));
        assert!(shell_incomplete("for x in a; do\n"));
        assert!(shell_incomplete("echo a |\n"));
        assert!(shell_incomplete("echo a &&\n"));
        assert!(!shell_incomplete("if true; then\n echo x\nfi\n"));
        assert!(!shell_incomplete("echo hi\n"));
    }
}
struct ShellHelper {
    commands: Vec<String>,
    cwd: PathBuf,
    root: PathBuf,
    variables: Vec<String>,
}

impl Completer for ShellHelper {
    type Candidate = String;

    fn complete(
        &self,
        line: &str,
        pos: usize,
        _ctx: &rustyline::Context<'_>,
    ) -> rustyline::Result<(usize, Vec<String>)> {
        Ok(complete_line(
            &self.commands,
            &self.cwd,
            &self.root,
            &self.variables,
            line,
            pos,
        ))
    }
}

impl Hinter for ShellHelper {
    type Hint = String;
}

impl Highlighter for ShellHelper {}
impl Validator for ShellHelper {}
impl Helper for ShellHelper {}

fn history_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|dir| dir.join(".wasm-shell_history"))
}
fn complete_line(
    commands: &[String],
    cwd: &std::path::Path,
    root: &std::path::Path,
    variables: &[String],
    line: &str,
    pos: usize,
) -> (usize, Vec<String>) {
    let start = line[..pos]
        .rfind(|ch: char| ch.is_whitespace())
        .map(|index| index + 1)
        .unwrap_or(0);
    if start == 0 {
        let prefix = &line[..pos];
        return (
            start,
            commands
                .iter()
                .filter(|command| command.starts_with(prefix))
                .cloned()
                .collect(),
        );
    }

    let word = &line[start..pos];
    if let Some(prefix) = word.strip_prefix("${") {
        let mut matches: Vec<String> = variables
            .iter()
            .filter(|name| name.starts_with(prefix))
            .map(|name| format!("${{{name}}}"))
            .collect();
        matches.sort();
        return (start, matches);
    }
    if let Some(prefix) = word.strip_prefix('$') {
        let mut matches: Vec<String> = variables
            .iter()
            .filter(|name| name.starts_with(prefix))
            .map(|name| format!("${name}"))
            .collect();
        matches.sort();
        return (start, matches);
    }
    if word.starts_with('-') {
        return (start, Vec::new());
    }
    let split = word.rfind(|ch: char| ch == '/' || ch == '\\');
    let (dir_part, name_prefix) = match split {
        Some(index) => (&word[..=index], &word[index + 1..]),
        None => ("", word),
    };
    let absolute = dir_part.starts_with('/');
    if dir_part.starts_with('\\') {
        return (start, Vec::new());
    }
    let directory = if absolute {
        root.join(dir_part.trim_start_matches('/'))
    } else if dir_part.is_empty() {
        cwd.to_path_buf()
    } else {
        cwd.join(dir_part.trim_matches(|ch| ch == '/' || ch == '\\'))
    };
    let Ok(entries) = std::fs::read_dir(directory) else {
        return (start, Vec::new());
    };
    let mut matches = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(name_prefix) {
            continue;
        }
        let mut display = format!("{dir_part}{name}");
        if entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            display.push('/');
        }
        matches.push(display);
    }
    matches.sort();
    (start, matches)
}

#[cfg(test)]
mod completion_tests {
    use super::complete_line;
    use std::path::Path;

    #[test]
    fn completes_first_command_word() {
        let commands = vec!["cat".to_string(), "echo".to_string(), "export".to_string()];
        let (start, matches) =
            complete_line(&commands, Path::new("."), Path::new("."), &[], "e", 1);
        assert_eq!(start, 0);
        assert_eq!(matches, vec!["echo".to_string(), "export".to_string()]);
    }

    #[test]
    fn completes_file_arguments() {
        let dir = std::env::temp_dir().join(format!("wasm-shell-complete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("adir")).expect("dir");
        std::fs::write(dir.join("alpha.txt"), "x").expect("alpha");
        std::fs::write(dir.join("beta.txt"), "x").expect("beta");

        let commands = vec!["cat".to_string()];
        let (start, matches) = complete_line(&commands, &dir, &dir, &[], "cat al", 6);
        assert_eq!(start, 4);
        assert_eq!(matches, vec!["alpha.txt".to_string()]);

        let (_, matches) = complete_line(&commands, &dir, &dir, &[], "cat a", 5);
        assert_eq!(matches, vec!["adir/".to_string(), "alpha.txt".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn completes_variables() {
        let commands = vec!["echo".to_string()];
        let vars = vec!["FOO".to_string(), "FOBAR".to_string()];
        let (start, matches) = complete_line(
            &commands,
            Path::new("."),
            Path::new("."),
            &vars,
            "echo $FO",
            8,
        );
        assert_eq!(start, 5);
        assert_eq!(matches, vec!["$FOBAR".to_string(), "$FOO".to_string()]);

        let (_, matches) = complete_line(
            &commands,
            Path::new("."),
            Path::new("."),
            &vars,
            "echo ${FOO",
            10,
        );
        assert_eq!(matches, vec!["${FOO}".to_string()]);
    }

    #[test]
    fn completes_absolute_guest_paths() {
        let dir = std::env::temp_dir().join(format!("wasm-shell-abs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).expect("dir");
        std::fs::write(dir.join("foo.txt"), "x").expect("file");
        let commands = vec!["cat".to_string()];
        let (start, matches) = complete_line(&commands, &dir, &dir, &[], "cat /fo", 7);
        assert_eq!(start, 4);
        assert_eq!(matches, vec!["/foo.txt".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
