//! Bash compatibility: source and read.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn registry(root: &std::path::Path) -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn source_runs_in_current_session_with_args() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-source-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(
        dir.join("script.sh"),
        "X=from-source\necho \"arg:$1:$2\"\n",
    )
    .expect("write");
    std::fs::write(
        dir.join("shift.sh"),
        "echo \"before:$1:$2\"\nshift\necho \"after:$1\"\nshift 5\necho \"bad=$?\"\n",
    )
    .expect("write");

    let registry = registry(&dir);
    let output = registry
        .run_line("source script.sh one two; echo X=$X", &[])
        .expect("run");
    assert_eq!(output.exit_code, 0);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("arg:one:two"), "{stdout}");
    assert!(stdout.contains("X=from-source"), "{stdout}");

    let output = registry
        .run_line("source shift.sh one two", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("before:one:two"), "{stdout}");
    assert!(stdout.contains("after:two"), "{stdout}");
    assert!(stdout.contains("bad=1"), "{stdout}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn read_assigns_fields_and_reports_eof() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    let output = registry
        .run_line("read A B; echo \"$A/$B\"", b"one two\n")
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("one/two"));

    let output = registry
        .run_line("read X; echo \"crlf:$X\"", b"hello\r\n")
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("crlf:hello"));

    let output = registry
        .run_line("read -p 'Name: ' N; echo \"$N\"", b"bob\n")
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("bob"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Name: "));

    let output = registry
        .run_line("read -n 3 X; echo \"[$X]\"", b"abcdef\n")
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("[abc]"));

    let output = registry
        .run_line("read -t 1 X", b"")
        .expect("run");
    assert_eq!(output.exit_code, 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("-t is not supported"));

    let output = registry
        .run_line("read -s S; echo \"[$S]\"", b"quiet\n")
        .expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("[quiet]"));

    let output = registry.run_line("read X", b"").expect("run");
    assert_eq!(output.exit_code, 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("end of file"));

    let _ = std::fs::remove_dir_all(&dir);
}