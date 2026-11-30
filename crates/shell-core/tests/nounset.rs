//! `set -u` / `set +u`.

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
fn nounset_rejects_unbound_variables() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-nounset-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let err = registry
        .run_line_in_session("set -u; echo $NOPE", &[], &mut session)
        .unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("unbound variable"));

    let err = registry
        .run_line_in_session("echo ${NOPE}", &[], &mut session)
        .unwrap_err();
    assert_eq!(err.exit_code(), 2);

    let output = registry
        .run_line_in_session("set +u; echo x$NOPE", &[], &mut session)
        .expect("plus u");
    assert_eq!(output.stdout, b"x\n".to_vec());

    registry
        .run_line_in_session("set -u", &[], &mut session)
        .expect("set u");
    let output = registry
        .run_line_in_session("echo $?", &[], &mut session)
        .expect("status is not a variable");
    assert_eq!(output.stdout, b"0\n".to_vec());

    let _ = std::fs::remove_dir_all(&dir);
}
