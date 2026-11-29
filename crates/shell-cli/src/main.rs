use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use shell_core::{Registry, Sandbox};

enum Mode {
    /// Legacy: run one component directly.
    Component { path: String, args: Vec<String> },
    /// Parse a line and dispatch it through the module registry.
    Command(String),
    /// List registered commands.
    List,
}

struct Cli {
    modules: PathBuf,
    root: PathBuf,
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
    let mut mode = None;

    while let Some(arg) = argv.next() {
        // A component path switches to legacy single-module mode; everything
        // after it belongs to the module's argv.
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
            "-l" | "--list" => mode = Some(Mode::List),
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
        mode,
    })
}

fn run(cli: Cli) -> Result<u8> {
    let engine = shell_core::engine()?;
    let sandbox = Sandbox::validated(cli.root.clone())?;

    match cli.mode {
        Mode::Component { path, args } => {
            let output = shell_core::run(&engine, &path, &args, &[], &sandbox)?;
            write_output(&output)?;
            Ok(clamp_exit(output.exit_code))
        }
        Mode::List => {
            let registry = Registry::discover(engine, &cli.modules, sandbox)?;
            for command in registry.commands() {
                println!("{command}");
            }
            Ok(0)
        }
        Mode::Command(line) => {
            let registry = Registry::discover(engine, &cli.modules, sandbox)?;
            match registry.run_line(&line, &[]) {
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
  shell-cli <module.component.wasm> [args...]\n\
\n\
OPTIONS:\n\
  -c <line>          parse and execute one command line\n\
  -m, --modules <d>  modules directory (default: ./modules)\n\
  --root <dir>       sandbox root exposed to modules (default: .)\n\
  -l, --list         list registered commands\n\
  -h, --help         show this help"
    );
}
