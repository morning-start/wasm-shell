//! Native PATH execution on the Windows Bash mainline.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn registry(root: &std::path::Path, native: bool) -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox)
        .expect("registry")
        .allow_native(native)
}

#[cfg(windows)]
#[test]
fn native_process_and_sandbox_gate() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-native-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");

    let native = registry(&dir, true);
    let output = native
        .run_line("cmd /C echo native-ok", &[])
        .expect("native");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("native-ok"));

    let sandboxed = registry(&dir, false);
    let output = sandboxed.run_line("cmd /C echo no", &[]).expect("run");
    assert_eq!(output.exit_code, 126);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("permission denied: native execution is disabled"),
        "{stderr}"
    );

    // A wasm module and a shell builtin must still resolve in sandbox mode.
    let output = sandboxed.run_line("echo still-here", &[]).expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("still-here"));

    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn cmd_script_runs_through_cmd_exe() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-cmd-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let script = dir.join("hello.cmd");
    std::fs::write(&script, "@echo hello-cmd\r\n").expect("write");

    let native = registry(&dir, true);
    let line = format!("\"{}\"", script.display());
    let output = native.run_line(&line, &[]).expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("hello-cmd"));

    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn exported_variables_reach_native_children() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-env-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let native = registry(&dir, true);
    let output = native
        .run_line("export WASM_TEST=hello; cmd /C echo %WASM_TEST%", &[])
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("hello"));

    let sandboxed = registry(&dir, false);
    let output = sandboxed
        .run_line("export WASM_TEST=hello; cmd /C echo %WASM_TEST%", &[])
        .expect("run");
    assert_eq!(output.exit_code, 126);
    assert!(String::from_utf8_lossy(&output.stderr).contains("permission denied"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("hello"));
    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn native_pipeline_runs_stage_by_stage() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");

    let native = registry(&dir, true);
    let output = native
        .run_line("cmd /C echo hello | cmd /C findstr hello", &[])
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("hello"));

    let output = native
        .run_line("cmd /C echo hello | cmd /C findstr absent", &[])
        .expect("run");
    assert_eq!(output.exit_code, 1);

    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn powershell_script_runs() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-ps1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let script = dir.join("hello.ps1");
    std::fs::write(&script, "Write-Output 'ps1-ok'\r\n").expect("write");

    let native = registry(&dir, true);
    let line = format!("\"{}\"", script.display());
    let output = native.run_line(&line, &[]).expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("ps1-ok"));

    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn expanded_native_pipeline_streams() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-pipe-var-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let native = registry(&dir, true);
    let output = native
        .run_line("cmd /C echo hello |& cmd /C findstr hello", &[])
        .expect("run");
    assert_eq!(output.exit_code, 0);

    let output = native
        .run_line("X=cmd; $X /C echo hello | $X /C findstr hello", &[])
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("hello"));
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn export_minus_n_unexports_without_unsetting() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-unexport-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir, false);
    let output = registry
        .run_line("export X=hello; export -n X; export; echo ready", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("X="), "{stdout}");
    assert!(stdout.contains("ready"));

    let output = registry
        .run_line("export Y=hello; export -p; echo done", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Y="), "{stdout}");
    assert!(stdout.contains("done"));
    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn type_reports_native_and_builtin() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-type-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let native = registry(&dir, true);
    let output = native
        .run_line("type cmd; type echo; type nope", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("cmd is"), "{stdout}");
    assert!(stdout.contains("echo is"), "{stdout}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("not found"));
    assert_eq!(output.exit_code, 1);
    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn pipeline_stdin_larger_than_pipe_buffer() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-bigstdin-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let native = registry(&dir, true);
    // ~400 KiB across 400 short lines: well past the 64 KiB Windows pipe
    // buffer, so a synchronous stdin write in the parent would deadlock.
    // Lines stay under findstr's 8 KiB per-line limit.
    let mut contents = String::new();
    for _ in 0..400 {
        contents.push_str(&"x".repeat(1000));
        contents.push('\n');
    }
    let path = dir.join("big.txt");
    std::fs::write(&path, contents).expect("write");
    let mut session = shell_core::Session::new(&shell_core::Vars::default());
    let line = format!(
        "cmd /C type \"{}\" | cmd /C findstr x",
        path.to_string_lossy()
    );
    let output = native
        .run_line_in_session(&line, &[], &mut session)
        .expect("run");
    assert_eq!(
        output.exit_code,
        0,
        "stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.len() > 100_000, "{}", output.stdout.len());
    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn sandbox_mode_denies_external_commands() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-deny-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let sandboxed = registry(&dir, false);

    let output = sandboxed.run_line("cmd /C echo nope", &[]).expect("run");
    assert_eq!(output.exit_code, 126);
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("permission denied: native execution is disabled"),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    // Builtins and wasm modules are unaffected by the native veto.
    let output = sandboxed.run_line("echo builtin-ok", &[]).expect("run");
    assert_eq!(output.exit_code, 0);

    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn native_children_do_not_inherit_the_host_environment() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-envleak-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let native = registry(&dir, true);

    // A variable the host has but the session never exported must not reach
    // the child: cmd.exe echoes %NAME% verbatim when it is unset.
    unsafe { std::env::set_var("WASM_LEAK_PROBE", "should-not-appear") };
    let output = native
        .run_line("cmd /C echo [%WASM_LEAK_PROBE%]", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("should-not-appear"), "{stdout}");
    assert!(stdout.contains("[%WASM_LEAK_PROBE%]"), "{stdout}");

    // An exported session variable still reaches the child.
    let output = native
        .run_line("export WASM_SENT=on; cmd /C echo [%WASM_SENT%]", &[])
        .expect("run");
    assert!(String::from_utf8_lossy(&output.stdout).contains("[on]"));

    unsafe { std::env::remove_var("WASM_LEAK_PROBE") };
    let _ = std::fs::remove_dir_all(&dir);
}
