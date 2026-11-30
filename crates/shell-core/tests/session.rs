//! Persistent sessions, positional parameters, and exit.

use std::fs;
use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox, Session, Vars};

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
fn positional_parameters_expand() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("session-args");
    let registry = registry(&dir);
    let vars = Vars::from_pairs([
        ("0", "script.sh"),
        ("1", "alpha"),
        ("2", "beta"),
    ]);

    let output = registry
        .run_line_with("echo $0; echo $1 $2", &[], &vars)
        .expect("run");
    assert_eq!(output.stdout, b"script.sh\nalpha beta\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn session_keeps_variables_and_exit_stops_the_line() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = temp_dir("session-state");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    registry
        .run_line_in_session("A=1", &[], &mut session)
        .expect("assign");
    let output = registry
        .run_line_in_session("echo $A", &[], &mut session)
        .expect("read");
    assert_eq!(output.stdout, b"1\n".to_vec());

    let output = registry
        .run_line_in_session("echo before; exit 3; echo after", &[], &mut session)
        .expect("exit");
    assert_eq!(output.stdout, b"before\n".to_vec());
    assert_eq!(output.exit_code, 3);
    assert_eq!(session.exit_requested, Some(3));
    let _ = fs::remove_dir_all(&dir);
}
