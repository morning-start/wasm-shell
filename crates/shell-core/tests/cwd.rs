//! Logical cwd: cd/pwd affect relative module paths, glob, and test.

use std::fs;
use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox, Session, Vars};

#[test]
fn cd_changes_relative_resolution_and_stays_in_root() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("cat/cat.component.wasm").exists()
        || !modules.join("ls/ls.component.wasm").exists()
        || !modules.join("echo/echo.component.wasm").exists()
    {
        eprintln!("skipping: build cat/ls/echo first");
        return;
    }

    let dir = std::env::temp_dir().join(format!("wasm-shell-cwd-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("sub")).expect("mkdir");
    fs::write(dir.join("sub/a.txt"), b"inside").expect("write");

    let sandbox = Sandbox::new(vec![Mount {
        host: dir.clone(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules, sandbox).expect("registry");
    let mut session = Session::new(&Vars::default());

    assert_eq!(
        registry
            .run_line_in_session("pwd", &[], &mut session)
            .expect("pwd")
            .stdout,
        b"/\n".to_vec()
    );

    registry
        .run_line_in_session("cd sub", &[], &mut session)
        .expect("cd");
    assert_eq!(
        registry
            .run_line_in_session("pwd", &[], &mut session)
            .expect("pwd")
            .stdout,
        b"/sub\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line_in_session("ls", &[], &mut session)
            .expect("ls")
            .stdout,
        b"a.txt\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line_in_session("cat a.txt", &[], &mut session)
            .expect("cat")
            .stdout,
        b"inside".to_vec()
    );
    assert_eq!(
        registry
            .run_line_in_session("echo *.txt", &[], &mut session)
            .expect("glob")
            .stdout,
        b"a.txt\n".to_vec()
    );
    assert_eq!(
        registry
            .run_line_in_session("test -f a.txt; echo $?", &[], &mut session)
            .expect("test")
            .stdout,
        b"0\n".to_vec()
    );

    registry
        .run_line_in_session("cd ..", &[], &mut session)
        .expect("up");
    assert_eq!(session.cwd, "/");

    registry
        .run_line_in_session("cd /sub", &[], &mut session)
        .expect("absolute");
    assert_eq!(session.cwd, "/sub");

    let output = registry
        .run_line_in_session("cd missing", &[], &mut session)
        .expect("missing");
    assert_eq!(output.exit_code, 1);
    assert!(!output.stderr.is_empty());

    let output = registry
        .run_line_in_session("cd ..; pwd", &[], &mut session)
        .expect("root");
    assert_eq!(output.stdout, b"/\n".to_vec());

    let _ = fs::remove_dir_all(&dir);
}
#[test]
fn cd_dash_returns_to_previous_directory() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-cdash-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).expect("mkdir");
    let sandbox = Sandbox::new(vec![Mount {
        host: dir.clone(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules, sandbox).expect("registry");
    let mut session = Session::new(&Vars::default());

    registry
        .run_line_in_session("cd sub", &[], &mut session)
        .expect("cd sub");
    let output = registry
        .run_line_in_session("cd -", &[], &mut session)
        .expect("cd -");
    assert_eq!(output.stdout, b"/\n".to_vec());
    assert_eq!(session.cwd, "/");
    assert_eq!(session.vars.get("OLDPWD"), Some("/sub"));
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn cd_without_argument_uses_home() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-home-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).expect("mkdir");
    let sandbox = Sandbox::new(vec![Mount {
        host: dir.clone(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules, sandbox).expect("registry");
    let mut session = Session::new(&Vars::from_pairs([("HOME", "/sub")]));

    registry
        .run_line_in_session("cd", &[], &mut session)
        .expect("cd");
    assert_eq!(session.cwd, "/sub");
    registry
        .run_line_in_session("cd ~", &[], &mut session)
        .expect("cd ~");
    assert_eq!(session.cwd, "/sub");
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn pwd_physical_reports_host_path() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-pwdp-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).expect("mkdir");
    let sandbox = Sandbox::new(vec![Mount {
        host: dir.clone(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules, sandbox).expect("registry");
    let mut session = Session::new(&Vars::default());

    registry
        .run_line_in_session("cd sub", &[], &mut session)
        .expect("cd");
    let logical = registry
        .run_line_in_session("pwd", &[], &mut session)
        .expect("pwd")
        .stdout;
    assert_eq!(logical, b"/sub\n".to_vec());

    let physical = registry
        .run_line_in_session("pwd -P", &[], &mut session)
        .expect("pwd -P")
        .stdout;
    let text = String::from_utf8_lossy(&physical).to_string();
    assert!(text.to_lowercase().contains("wasm-shell-pwdp"), "{text}");
    assert!(!text.trim().starts_with('/'), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
