//! `set -o pipefail`.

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
fn pipefail_promotes_nonzero_pipeline_status() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists()
        || !modules.join("cat/cat.component.wasm").exists()
    {
        eprintln!("skipping: build echo and cat first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-pipefail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let output = registry
        .run_line_in_session("false | cat", &[], &mut session)
        .expect("default");
    assert_eq!(output.exit_code, 0);

    registry
        .run_line_in_session("set -o pipefail", &[], &mut session)
        .expect("set");
    let output = registry
        .run_line_in_session("false | cat", &[], &mut session)
        .expect("pipefail");
    assert_eq!(output.exit_code, 1);

    let output = registry
        .run_line_in_session("true | false", &[], &mut session)
        .expect("last fails");
    assert_eq!(output.exit_code, 1);

    registry
        .run_line_in_session("set +o pipefail", &[], &mut session)
        .expect("unset");
    let output = registry
        .run_line_in_session("false | cat", &[], &mut session)
        .expect("restored");
    assert_eq!(output.exit_code, 0);

    let _ = std::fs::remove_dir_all(&dir);
}
