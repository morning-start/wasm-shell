//! ERR trap.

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
fn err_trap_runs_on_failure_but_not_in_conditions() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-err-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    let output = registry
        .run_line("trap 'echo err-trap' ERR; false; echo after", &[])
        .expect("run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("err-trap"), "{stdout}");
    assert!(stdout.contains("after"), "{stdout}");

    let output = registry
        .run_line("trap 'echo err-trap' ERR; true; echo clean", &[])
        .expect("run");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("err-trap"));

    let output = registry
        .run_line(
            "trap 'echo err-trap' ERR; if false; then echo no; fi; echo done",
            &[],
        )
        .expect("run");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("err-trap"));

    let output = registry
        .run_line(
            "trap 'echo err-trap' ERR; trap - ERR; false; echo after",
            &[],
        )
        .expect("run");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("err-trap"));

    let _ = std::fs::remove_dir_all(&dir);
}
