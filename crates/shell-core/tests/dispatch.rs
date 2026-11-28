//! End-to-end: parse a command line, resolve it through the registry, execute.
//!
//! Requires `modules/echo/echo.component.wasm`; skipped when absent.

use std::path::PathBuf;

fn modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules")
}

#[test]
fn dispatches_echo_through_registry() {
    if !modules_dir().join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build modules/echo first (scripts/build-module.ps1 echo)");
        return;
    }

    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules_dir()).expect("registry");
    let output = registry.run_line("echo hello world").expect("run");

    assert_eq!(output.stdout, "hello world\n");
    assert_eq!(output.stderr, "");
    assert_eq!(output.exit_code, 0);
}

#[test]
fn unknown_command_is_127() {
    let engine = shell_core::engine().expect("engine");
    let Ok(registry) = shell_core::Registry::discover(engine, modules_dir()) else {
        return;
    };

    let err = registry.run_line("definitely-not-a-command").unwrap_err();
    assert_eq!(err.exit_code(), 127);
    assert!(err.to_string().contains("command not found"));
}

#[test]
fn pipeline_is_rejected_with_exit_2() {
    let engine = shell_core::engine().expect("engine");
    let Ok(registry) = shell_core::Registry::discover(engine, modules_dir()) else {
        return;
    };

    let err = registry.run_line("echo a | echo b").unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("pipeline"));
}
