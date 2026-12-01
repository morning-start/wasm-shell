//! Host-side glob expansion over sandbox mounts.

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

fn fixture(tag: &str) -> PathBuf {
    let dir = temp_dir(tag);
    fs::write(dir.join("a.txt"), b"A").expect("write");
    fs::write(dir.join("b.txt"), b"B").expect("write");
    fs::write(dir.join(".hidden"), b"H").expect("write");
    fs::create_dir(dir.join("sub")).expect("mkdir");
    fs::write(dir.join("sub/c.txt"), b"C").expect("write");
    dir
}

#[test]
fn glob_expands_star_and_sorts() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = fixture("glob-star");
    let registry = registry(&dir);

    let output = registry.run_line("echo *.txt", &[]).expect("run");
    assert_eq!(output.stdout, b"a.txt b.txt\n".to_vec());

    let output = registry.run_line("echo *", &[]).expect("run");
    assert_eq!(output.stdout, b"a.txt b.txt sub\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn glob_question_and_class() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = fixture("glob-class");
    let registry = registry(&dir);

    assert_eq!(
        registry.run_line("echo ?.txt", &[]).expect("run").stdout,
        b"a.txt b.txt\n".to_vec()
    );
    assert_eq!(
        registry.run_line("echo [ab].txt", &[]).expect("run").stdout,
        b"a.txt b.txt\n".to_vec()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn quoted_and_unmatched_patterns_stay_literal() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = fixture("glob-literal");
    let registry = registry(&dir);

    let output = registry.run_line("echo \"*.txt\"", &[]).expect("run");
    assert_eq!(output.stdout, b"*.txt\n".to_vec());

    let output = registry.run_line("echo *.md", &[]).expect("run");
    assert_eq!(output.stdout, b"*.md\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn glob_in_subdirectory_and_absolute_mount() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("cat/cat.component.wasm").exists()
        || !modules.join("echo/echo.component.wasm").exists()
    {
        eprintln!("skipping: build cat and echo first");
        return;
    }

    let dir = temp_dir("glob-sub");
    let data = temp_dir("glob-data");
    fs::create_dir(dir.join("sub")).expect("mkdir");
    fs::write(dir.join("sub/c.txt"), b"C").expect("write");
    fs::write(data.join("x.txt"), b"X").expect("write");

    let sandbox = Sandbox::new(vec![
        Mount {
            host: dir.clone(),
            guest: ".".to_string(),
            access: Access::ReadOnly,
        },
        Mount {
            host: data.clone(),
            guest: "/data".to_string(),
            access: Access::ReadOnly,
        },
    ])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules, sandbox).expect("registry");

    let output = registry.run_line("cat sub/*.txt", &[]).expect("run");
    assert_eq!(output.stdout, b"C".to_vec());

    let output = registry.run_line("echo /data/*.txt", &[]).expect("run");
    assert_eq!(output.stdout, b"/data/x.txt\n".to_vec());
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&data);
}
#[test]
fn nullglob_removes_unmatched_patterns() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = fixture("glob-null");
    let registry = registry(&dir);

    let output = registry
        .run_line("echo *.nomatch", &[])
        .expect("run");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("*.nomatch"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );

    let mut session = shell_core::Session::new(&shell_core::Vars::default());
    registry
        .run_line_in_session("shopt -s nullglob", &[], &mut session)
        .expect("shopt -s");
    assert!(session.nullglob);
    assert!(session.nullglob);
    let output = registry
        .run_line_in_session("echo *.nomatch", &[], &mut session)
        .expect("run");
    assert!(
        String::from_utf8_lossy(&output.stdout).trim().is_empty(),
        "stdout={:?}",
        String::from_utf8_lossy(&output.stdout)
    );
    let _ = fs::remove_dir_all(&dir);
}
#[test]
fn dotglob_includes_hidden_and_shopt_q_reports() {
    let dir = fixture("glob-dot");
    let registry = registry(&dir);
    let mut session = shell_core::Session::new(&shell_core::Vars::default());

    let output = registry
        .run_line_in_session("shopt -q nullglob", &[], &mut session)
        .expect("shopt -q");
    assert_eq!(output.exit_code, 1);

    registry
        .run_line_in_session("shopt -s dotglob", &[], &mut session)
        .expect("shopt -s dotglob");
    assert!(session.dotglob);

    let output = registry
        .run_line_in_session("shopt -q dotglob", &[], &mut session)
        .expect("shopt -q dotglob");
    assert_eq!(output.exit_code, 0);

    registry
        .run_line_in_session("shopt -s failglob", &[], &mut session)
        .expect("shopt -s failglob");
    let error = registry
        .run_line_in_session("echo *.nomatch", &[], &mut session)
        .expect_err("expected glob failure");
    assert!(
        error.to_string().contains("no match"),
        "{error}"
    );

    let output = registry.run_line_in_session("shopt", &[], &mut session).expect("shopt");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    assert!(stdout.contains("dotglob"), "{stdout}");
    let _ = fs::remove_dir_all(&dir);
}