//! Ctrl-C interrupt flag and INT trap.

use std::path::PathBuf;

use std::sync::Mutex;

use shell_core::{Access, Mount, Sandbox};

static INTERRUPT_LOCK: Mutex<()> = Mutex::new(());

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
fn int_trap_runs_after_interrupt() {
    let _guard = INTERRUPT_LOCK.lock().expect("lock");
    let dir = std::env::temp_dir().join(format!("wasm-shell-int-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    shell_core::interrupt::request();
    let output = registry
        .run_line("trap 'echo int-trap' INT; cmd /C echo no", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("int-trap"), "{stdout}");
    assert!(!stdout.contains("no"), "{stdout}");
    assert_eq!(output.exit_code, 130);
    assert!(!shell_core::interrupt::is_set());

    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn int_kills_native_pipeline() {
    let _guard = INTERRUPT_LOCK.lock().expect("lock");
    let dir = std::env::temp_dir().join(format!("wasm-shell-int-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    shell_core::interrupt::request();
    let output = registry
        .run_line("cmd /C echo hello | cmd /C findstr hello", &[])
        .expect("run");
    assert_eq!(output.exit_code, 130);
    assert!(!shell_core::interrupt::is_set());

    let _ = std::fs::remove_dir_all(&dir);
}
