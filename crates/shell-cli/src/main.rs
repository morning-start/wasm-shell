use anyhow::{Context, Result};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let component = args
        .next()
        .context("usage: shell-cli <module.component.wasm> [args...]")?;
    let args: Vec<String> = args.collect();

    // Built in shell-core so every entry point gets the same configuration
    // (component model on, same engine options).
    let engine = shell_core::engine()?;
    let output = shell_core::run(&engine, &component, &args)?;

    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    if output.exit_code != 0 {
        std::process::exit(output.exit_code as i32);
    }
    Ok(())
}
