//! Shell functions: definition, positional arguments, recursion limit.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox, Session, Vars};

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
fn functions_define_call_and_restore_positionals() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-func-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::from_pairs([("1", "outer")]));

    let output = registry
        .run_line_in_session("greet() { echo hi; }\ngreet", &[], &mut session)
        .expect("greet");
    assert_eq!(output.stdout, b"hi\n".to_vec());

    let output = registry
        .run_line_in_session("f() { echo $1; }\nf inner", &[], &mut session)
        .expect("arg");
    assert_eq!(output.stdout, b"inner\n".to_vec());

    let output = registry
        .run_line_in_session("echo $1", &[], &mut session)
        .expect("restore");
    assert_eq!(output.stdout, b"outer\n".to_vec());

    let output = registry
        .run_line_in_session(
            "outer() { inner; }\ninner() { echo nested; }\nouter",
            &[],
            &mut session,
        )
        .expect("nested");
    assert_eq!(output.stdout, b"nested\n".to_vec());

    let output = registry
        .run_line_in_session("loop() { loop; }\nloop", &[], &mut session)
        .expect("recursion");
    assert_eq!(output.exit_code, 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("nesting limit"));

    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn local_restores_outer_variable() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-local-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let output = registry
        .run_line(
            "f() { local X=inner; echo in:$X; }; X=outer; f; echo out:$X",
            &[],
        )
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("in:inner"), "{stdout}");
    assert!(stdout.contains("out:outer"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn unset_variable_and_function() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-unset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let output = registry
        .run_line(
            "X=1; unset X; echo [$X]; f() { echo hi; }; unset -f f; f",
            &[],
        )
        .expect("run");
    assert!(String::from_utf8_lossy(&output.stdout).contains("[]"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("command not found"));
    let _ = std::fs::remove_dir_all(&dir);
}
