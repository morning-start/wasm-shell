//! EXIT trap support.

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
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn exit_trap_runs_once() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-trap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    let output = registry
        .run_line("trap 'echo bye' EXIT; exit 3", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("bye"), "{stdout}");
    assert_eq!(output.exit_code, 3);

    let output = registry
        .run_line("trap 'echo bye' EXIT; trap - EXIT; exit 0", &[])
        .expect("run");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("bye"));

    let output = registry
        .run_line("trap 'echo bye' EXIT; trap -p EXIT", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("trap -- 'echo bye' EXIT"), "{stdout}");

    let output = registry.run_line("trap -l", &[]).expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("INT"), "{stdout}");
    assert!(stdout.contains("TERM"), "{stdout}");

    let _ = std::fs::remove_dir_all(&dir);
}
