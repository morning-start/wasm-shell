//! `set -e` / `set +e` minimal semantics.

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
fn errexit_stops_after_failure_but_not_in_conditions() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-errexit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let output = registry
        .run_line_in_session("set -e; false; echo after", &[], &mut session)
        .expect("errexit");
    assert_eq!(output.exit_code, 1);
    assert!(output.stdout.is_empty());

    let output = registry
        .run_line_in_session("set +e; false; echo after", &[], &mut session)
        .expect("plus e");
    assert_eq!(output.stdout, b"after\n".to_vec());
    assert_eq!(output.exit_code, 0);

    registry
        .run_line_in_session("set -e", &[], &mut session)
        .expect("set");
    let output = registry
        .run_line_in_session("if false; then echo no; fi; echo after", &[], &mut session)
        .expect("condition");
    assert_eq!(output.stdout, b"after\n".to_vec());

    let output = registry
        .run_line_in_session("false || echo fallback", &[], &mut session)
        .expect("or list");
    assert_eq!(output.stdout, b"fallback\n".to_vec());

    let _ = std::fs::remove_dir_all(&dir);
}
