//! break/continue inside for and while.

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
fn break_and_continue_in_for() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-loop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let output = registry
        .run_line_in_session(
            "for x in a b c; do if test \"$x\" = b; then continue; fi; echo $x; done",
            &[],
            &mut session,
        )
        .expect("continue");
    assert_eq!(output.stdout, b"a\nc\n".to_vec());

    let output = registry
        .run_line_in_session(
            "for x in a b c; do if test \"$x\" = b; then break; fi; echo $x; done; echo after",
            &[],
            &mut session,
        )
        .expect("break");
    assert_eq!(output.stdout, b"a\nafter\n".to_vec());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn break_stops_while() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-loop-while-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let output = registry
        .run_line_in_session("while true; do echo once; break; done", &[], &mut session)
        .expect("while");
    assert_eq!(output.stdout, b"once\n".to_vec());
    let _ = std::fs::remove_dir_all(&dir);
}
