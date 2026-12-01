//! Job Object kill-on-close for native children.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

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
fn dropping_registry_kills_background_child() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-job-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let marker = dir.join("late.txt");
    let command = format!(
        "cmd /C \"ping -n 5 127.0.0.1 >nul & echo late > {}\" &",
        marker.display()
    );

    let registry = registry(&dir);
    let limits = registry.job_limits().expect("job limits");
    assert_eq!(limits.2, 64);
    assert!(limits.0 > 0 && limits.1 >= limits.0);
    assert_eq!(registry.job_cpu_rate(), Some(5_000));
    registry.run_line(&command, &[]).expect("start");
    drop(registry);

    std::thread::sleep(std::time::Duration::from_secs(6));
    assert!(!marker.exists(), "job child should have been killed");

    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(windows)]
#[test]
fn job_limits_are_configurable() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-jobcfg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir).with_job_limits(64 * 1024 * 1024, 128 * 1024 * 1024, 8, 2500);
    let limits = registry.job_limits().expect("limits");
    assert_eq!(limits.0, 64 * 1024 * 1024);
    assert_eq!(limits.1, 128 * 1024 * 1024);
    assert_eq!(limits.2, 8);
    assert_eq!(registry.job_cpu_rate(), Some(2500));
    let _ = std::fs::remove_dir_all(&dir);
}
