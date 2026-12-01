//! Background jobs: &, jobs, wait.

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
    shell_core::Registry::discover(engine, modules, sandbox)
        .expect("registry")
        .allow_native(true)
}

#[cfg(windows)]
#[test]
fn background_job_is_listed_and_waited() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-jobs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    let output = registry
        .run_line_in_session("cmd /C ping -n 3 127.0.0.1 &", &[], &mut session)
        .expect("start");
    assert_eq!(output.exit_code, 0);

    let output = registry
        .run_line_in_session("jobs", &[], &mut session)
        .expect("jobs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("[1]"), "{stdout}");
    assert!(stdout.contains("ping"), "{stdout}");

    let output = registry
        .run_line_in_session("jobs -p", &[], &mut session)
        .expect("jobs -p");
    let pid = String::from_utf8_lossy(&output.stdout).trim().to_string();
    assert!(pid.parse::<u32>().is_ok(), "{pid}");

    let output = registry
        .run_line_in_session("jobs -r", &[], &mut session)
        .expect("jobs -r");
    assert!(String::from_utf8_lossy(&output.stdout).contains("ping"));

    let output = registry
        .run_line_in_session("jobs -s", &[], &mut session)
        .expect("jobs -s");
    assert!(String::from_utf8_lossy(&output.stdout).is_empty());

    let output = registry
        .run_line_in_session(&format!("wait {pid}"), &[], &mut session)
        .expect("wait pid");
    assert_eq!(output.exit_code, 0);
    assert!(session.jobs.is_empty());

    let output = registry
        .run_line_in_session("wait", &[], &mut session)
        .expect("wait");
    assert_eq!(output.exit_code, 0);
    assert!(session.jobs.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn kill_job_by_number() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-kill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    registry
        .run_line_in_session("cmd /C ping -n 20 127.0.0.1 &", &[], &mut session)
        .expect("start");
    assert_eq!(session.jobs.len(), 1);

    let output = registry
        .run_line_in_session("kill %1", &[], &mut session)
        .expect("kill");
    assert_eq!(output.exit_code, 0);
    assert!(session.jobs[0].done);

    registry
        .run_line_in_session("wait", &[], &mut session)
        .expect("wait");
    assert!(session.jobs.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn wait_n_returns_first_finished_job() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-waitn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    registry
        .run_line_in_session("cmd /C ping -n 2 127.0.0.1 &", &[], &mut session)
        .expect("start 1");
    registry
        .run_line_in_session("cmd /C ping -n 4 127.0.0.1 &", &[], &mut session)
        .expect("start 2");
    assert_eq!(session.jobs.len(), 2);

    let output = registry
        .run_line_in_session("wait -n", &[], &mut session)
        .expect("wait -n");
    assert_eq!(output.exit_code, 0);
    assert_eq!(session.jobs.len(), 1);

    registry
        .run_line_in_session("wait", &[], &mut session)
        .expect("wait");
    assert!(session.jobs.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn background_rejects_builtins() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-jobs-b-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let output = registry.run_line("echo hi &", &[]).expect("run");
    assert_eq!(output.exit_code, 2);
    assert!(String::from_utf8_lossy(&output.stderr).contains("only native"));
    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn disown_removes_job_without_waiting() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-disown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    registry
        .run_line_in_session("cmd /C ping -n 20 127.0.0.1 &", &[], &mut session)
        .expect("start");
    assert_eq!(session.jobs.len(), 1);

    let output = registry
        .run_line_in_session("disown %1", &[], &mut session)
        .expect("disown");
    assert_eq!(output.exit_code, 0);
    assert!(session.jobs.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}
