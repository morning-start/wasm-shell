//! `return` inside shell functions.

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
fn return_stops_function_and_sets_status() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-return-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let output = registry
        .run_line_in_session(
            "f() { echo before; return 3; echo after; }\nf; echo $?",
            &[],
            &mut session,
        )
        .expect("return");
    assert_eq!(output.stdout, b"before\n3\n".to_vec());

    let output = registry
        .run_line_in_session(
            "outer() { inner; echo outer-after; }\ninner() { echo inner; return 2; }\nouter",
            &[],
            &mut session,
        )
        .expect("nested return");
    assert_eq!(output.stdout, b"inner\nouter-after\n".to_vec());

    let output = registry
        .run_line_in_session("return 5", &[], &mut session)
        .expect("top level");
    assert_eq!(output.exit_code, 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("not in a function"));

    let _ = std::fs::remove_dir_all(&dir);
}
