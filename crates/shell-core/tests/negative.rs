//! Unsupported constructs must fail loudly with a searchable message.

use std::path::PathBuf;

fn registry(root: &std::path::Path) -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let sandbox = shell_core::Sandbox::new(vec![shell_core::Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: shell_core::Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn job_control_builtins_report_unsupported() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-neg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    for name in ["fg", "bg", "suspend"] {
        let output = registry.run_line(name, &[]).expect("run");
        assert_eq!(output.exit_code, 2, "{name}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("job control is not supported"),
            "{name}: {stderr}"
        );
        assert!(stderr.starts_with(name), "{name}: {stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
