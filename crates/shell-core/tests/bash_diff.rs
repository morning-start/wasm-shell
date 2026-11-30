//! Differential checks against bash for the supported subset. Skipped when
//! bash is not available on PATH.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use shell_core::{Access, Mount, Sandbox};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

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

fn bash_available() -> bool {
    Command::new("bash")
        .arg("-c")
        .arg("exit 0")
        .status()
        .is_ok()
}

#[test]
fn supported_subset_matches_bash_stdout() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    if !bash_available() {
        eprintln!("skipping: bash is not available");
        return;
    }

    let dir = temp_dir("bash-diff");
    fs::write(dir.join("f"), b"x").expect("write");
    fs::write(dir.join("a.txt"), b"A").expect("write");
    fs::write(dir.join("b.txt"), b"B").expect("write");

    let scripts = [
        "echo hi",
        "X=\"a b\"\necho \"$X\"",
        "for x in a b; do\n  echo $x\ndone",
        "if test -f f; then\n  echo yes\nelse\n  echo no\nfi",
        "echo *.txt",
        "false || echo fallback",
        "echo one; echo two",
    ];

    let registry = registry(&dir);
    for script in scripts {
        let mut child = Command::new("bash")
            .arg("-s")
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn bash");
        child
            .stdin
            .take()
            .expect("bash stdin")
            .write_all(script.as_bytes())
            .expect("write script");
        let bash = child.wait_with_output().expect("run bash");
        let expected = String::from_utf8_lossy(&bash.stdout);
        let output = registry.run_line(script, &[]).expect("shell-cli run");
        let actual = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            actual,
            expected,
            "stdout mismatch for {script:?} (bash stderr: {})",
            String::from_utf8_lossy(&bash.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
