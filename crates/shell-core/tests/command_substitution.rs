//! Command substitution: `$(...)` and backticks, executed through the registry.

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
fn dollar_paren_and_backticks() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("subst");
    let registry = registry(&dir);

    assert_eq!(
        registry
            .run_line("echo $(echo hi)", &[])
            .expect("run")
            .stdout,
        b"hi\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line("echo \"$(echo a b)\"", &[])
            .expect("run")
            .stdout,
        b"a b\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line("echo `echo backtick`", &[])
            .expect("run")
            .stdout,
        b"backtick\n".to_vec()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn assignment_nesting_and_trailing_newlines() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists()
        || !modules.join("cat/cat.component.wasm").exists()
    {
        eprintln!("skipping: build echo and cat first");
        return;
    }
    let dir = temp_dir("subst-nested");
    fs::write(dir.join("a.txt"), b"A\n").expect("write");
    let registry = registry(&dir);

    let script = "x=$(echo assigned)\necho $x\n";
    let output = registry.run_line(script, &[]).expect("run");
    assert_eq!(output.stdout, b"assigned\n".to_vec());

    assert_eq!(
        registry
            .run_line("echo $(echo $(echo nested))", &[])
            .expect("run")
            .stdout,
        b"nested\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line("echo $(cat a.txt)", &[])
            .expect("run")
            .stdout,
        b"A\n".to_vec()
    );
    let _ = fs::remove_dir_all(&dir);
}
