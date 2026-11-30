//! if/for/while/until and the test builtins.

use std::fs;
use std::path::PathBuf;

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

#[test]
fn if_branches_on_test() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("control-if");
    fs::write(dir.join("a.txt"), b"A").expect("write");
    fs::create_dir(dir.join("sub")).expect("mkdir");
    let registry = registry(&dir);

    let output = registry
        .run_line("if test -f a.txt; then echo yes; else echo no; fi", &[])
        .expect("run");
    assert_eq!(output.stdout, b"yes\n".to_vec());

    let output = registry
        .run_line("if [ -d sub ]; then echo dir; fi", &[])
        .expect("run");
    assert_eq!(output.stdout, b"dir\n".to_vec());

    let output = registry
        .run_line("if test -f missing; then echo no; fi", &[])
        .expect("run");
    assert!(output.stdout.is_empty());
    assert_eq!(output.exit_code, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn for_iterates_words_and_globs() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("control-for");
    fs::write(dir.join("a.txt"), b"A").expect("write");
    fs::write(dir.join("b.txt"), b"B").expect("write");
    let registry = registry(&dir);

    let output = registry
        .run_line("for x in a b; do echo $x; done", &[])
        .expect("run");
    assert_eq!(output.stdout, b"a\nb\n".to_vec());

    let output = registry
        .run_line("for f in *.txt; do echo $f; done", &[])
        .expect("run");
    assert_eq!(output.stdout, b"a.txt\nb.txt\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn while_until_and_script_text() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("control-while");
    let registry = registry(&dir);

    let output = registry
        .run_line("while false; do echo no; done; echo after", &[])
        .expect("run");
    assert_eq!(output.stdout, b"after\n".to_vec());

    let output = registry
        .run_line("until true; do echo no; done; echo after", &[])
        .expect("run");
    assert_eq!(output.stdout, b"after\n".to_vec());

    let script = "if test -z \"\"; then\n  echo empty\nfi\nfor x in 1 2; do\n  echo $x\ndone\n";
    let output = registry.run_line(script, &[]).expect("script");
    assert_eq!(output.stdout, b"empty\n1\n2\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_builtin_operators() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("control-test");
    fs::write(dir.join("f"), b"x").expect("write");
    let registry = registry(&dir);

    assert_eq!(
        registry
            .run_line("test -n x; echo $?", &[])
            .expect("run")
            .stdout,
        b"0\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line("test 1 -lt 2; echo $?", &[])
            .expect("run")
            .stdout,
        b"0\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line("[ -f f ] && echo ok", &[])
            .expect("run")
            .stdout,
        b"ok\n".to_vec()
    );
    let _ = fs::remove_dir_all(&dir);
}
