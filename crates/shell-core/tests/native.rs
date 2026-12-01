//! Native PATH execution on the Windows Bash mainline.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn registry(root: &std::path::Path, native: bool) -> shell_core::Registry {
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
        .allow_native(native)
}

#[cfg(windows)]
#[test]
fn native_process_and_sandbox_gate() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-native-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");

    let native = registry(&dir, true);
    let output = native
        .run_line("cmd /C echo native-ok", &[])
        .expect("native");
    assert_eq!(output.exit_code, 0);
    assert!(String::from_utf8_lossy(&output.stdout).contains("native-ok"));

    let sandboxed = registry(&dir, false);
    let output = sandboxed.run_line("cmd /C echo no", &[]).expect("run");
    assert_eq!(output.exit_code, 127);
    assert!(String::from_utf8_lossy(&output.stderr).contains("not found"));

    let _ = std::fs::remove_dir_all(&dir);
}
