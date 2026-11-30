//! Field splitting subset: unquoted expansions split, quoted words stay one field.

use std::fs;
use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox, Vars};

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

#[test]
fn unquoted_variable_splits_quoted_does_not() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("split");
    let registry = registry(&dir);
    let vars = Vars::from_pairs([("X", "a b")]);

    let output = registry
        .run_line_with("for x in $X; do echo [$x]; done", &[], &vars)
        .expect("run");
    assert_eq!(output.stdout, b"[a]\n[b]\n".to_vec());

    let output = registry
        .run_line_with("for x in \"$X\"; do echo [$x]; done", &[], &vars)
        .expect("run");
    assert_eq!(output.stdout, b"[a b]\n".to_vec());

    let output = registry
        .run_line_with("for x in $UNSET; do echo no; done", &[], &vars)
        .expect("run");
    assert!(output.stdout.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn glob_after_unquoted_expansion() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("split-glob");
    fs::write(dir.join("a.txt"), b"A").expect("write");
    fs::write(dir.join("b.txt"), b"B").expect("write");
    let registry = registry(&dir);
    let vars = Vars::from_pairs([("G", "*.txt")]);

    let output = registry
        .run_line_with("for f in $G; do echo $f; done", &[], &vars)
        .expect("run");
    assert_eq!(output.stdout, b"a.txt\nb.txt\n".to_vec());

    let output = registry
        .run_line_with("for f in \"$G\"; do echo \"$f\"; done", &[], &vars)
        .expect("run");
    assert_eq!(output.stdout, b"*.txt\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}
