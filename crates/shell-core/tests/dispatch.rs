//! End-to-end: parse, resolve through the registry, execute.
//!
//! Requires built modules; individual tests skip when their component is absent.

use std::path::PathBuf;

fn modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules")
}

fn registry() -> Option<shell_core::Registry> {
    if !modules_dir().join("echo/echo.component.wasm").exists()
        || !modules_dir().join("cat/cat.component.wasm").exists()
    {
        eprintln!("skipping: build modules/echo and modules/cat first");
        return None;
    }
    let engine = shell_core::engine().expect("engine");
    let sandbox = shell_core::Sandbox::read_only(modules_dir());
    Some(shell_core::Registry::discover(engine, modules_dir(), sandbox).expect("registry"))
}

#[test]
fn dispatches_echo_through_registry() {
    let Some(registry) = registry() else { return };
    let output = registry.run_line("echo hello world", &[]).expect("run");

    assert_eq!(output.stdout, b"hello world\n".to_vec());
    assert!(output.stderr.is_empty());
    assert_eq!(output.exit_code, 0);
}

#[test]
fn pipeline_feeds_stdout_into_next_stdin() {
    let Some(registry) = registry() else { return };

    let output = registry.run_line("echo hello | cat", &[]).expect("run");
    assert_eq!(output.stdout, b"hello\n".to_vec());
    assert_eq!(output.exit_code, 0);

    let output = registry
        .run_line("echo hello | cat | cat", &[])
        .expect("run");
    assert_eq!(output.stdout, b"hello\n".to_vec());
}

#[test]
fn cat_copies_binary_stdin_in_pipeline() {
    let Some(registry) = registry() else { return };

    let bytes = [0u8, 255, 1];
    let output = registry.run_line("cat", &bytes).expect("run");
    assert_eq!(output.stdout, bytes.to_vec());
}

#[test]
fn assignments_persist_and_last_status_expands() {
    let Some(registry) = registry() else { return };

    let output = registry.run_line("FOO=bar\necho $FOO", &[]).expect("run");
    assert_eq!(output.stdout, b"bar\n".to_vec());

    let output = registry
        .run_line("grep x no-such\necho $?", &[])
        .expect("run");
    assert_eq!(output.stdout, b"2\n".to_vec());
}

#[test]
fn temporary_assignment_does_not_change_the_same_command() {
    let Some(registry) = registry() else { return };

    let output = registry.run_line("FOO=bar echo $FOO", &[]).expect("run");
    assert_eq!(output.stdout, b"\n".to_vec());
}

#[test]
fn lists_gate_on_status() {
    let Some(registry) = registry() else { return };

    let output = registry.run_line("echo a; echo b", &[]).expect("run");
    assert_eq!(output.stdout, b"a\nb\n".to_vec());

    let output = registry
        .run_line("grep x no-such || echo fallback", &[])
        .expect("run");
    assert_eq!(output.stdout, b"fallback\n".to_vec());
    assert_eq!(output.exit_code, 0);

    let output = registry
        .run_line("grep x no-such && echo no", &[])
        .expect("run");
    assert!(output.stdout.is_empty());
    assert_eq!(output.exit_code, 2);

    let output = registry
        .run_line("echo a; grep x no-such; echo b", &[])
        .expect("run");
    assert_eq!(output.stdout, b"a\nb\n".to_vec());
    assert_eq!(output.exit_code, 0);
}

#[test]
fn missing_command_does_not_abort_the_list() {
    let Some(registry) = registry() else { return };

    let output = registry
        .run_line("definitely-missing; echo after", &[])
        .expect("run");
    assert_eq!(output.stdout, b"after\n".to_vec());
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stderr).contains("command not found"));

    let output = registry
        .run_line("definitely-missing || echo fallback", &[])
        .expect("run");
    assert_eq!(output.stdout, b"fallback\n".to_vec());
}

#[test]
fn unknown_command_is_127() {
    let Some(registry) = registry() else { return };

    let output = registry
        .run_line("definitely-not-a-command", &[])
        .expect("run");
    assert_eq!(output.exit_code, 127);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("command not found"), "{stderr}");

    let output = registry
        .run_line("echo a | definitely-not-a-command", &[])
        .expect("run");
    assert_eq!(output.exit_code, 127);
    assert!(String::from_utf8_lossy(&output.stderr).contains("command not found"));
}

#[test]
fn unsupported_syntax_is_exit_2() {
    let Some(registry) = registry() else { return };

    let err = registry.run_line("echo a & echo b", &[]).unwrap_err();
    assert_eq!(err.exit_code(), 2);

    let err = registry.run_line("echo $((1 + 1))", &[]).unwrap_err();
    assert_eq!(err.exit_code(), 2);
}
