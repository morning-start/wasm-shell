//! Windows path handling: long paths and extended prefixes.

use std::path::{Path, PathBuf};

use shell_core::{Access, Mount, Sandbox};

fn registry(root: &Path) -> shell_core::Registry {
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
fn long_path_beyond_max_path() {
    let base = std::env::temp_dir().join(format!("wasm-shell-long-{}", std::process::id()));
    std::fs::create_dir_all(&base).expect("base");
    let mut deep = base.clone();
    deep.push("a".repeat(180));
    deep.push("deep-end-marker");
    let extended = PathBuf::from(format!(r"\\?\{}", deep.to_string_lossy()));
    std::fs::create_dir_all(&extended).expect("deep dir");
    std::fs::write(extended.join("marker.txt"), "x").expect("marker");

    let registry = registry(&extended);
    let output = registry.run_line("cmd /C cd", &[]).expect("run");
    assert_eq!(output.exit_code, 0);
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("deep-end-marker"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );

    let _ = std::fs::remove_dir_all(&extended);
    let _ = std::fs::remove_dir_all(&base);
}
#[cfg(windows)]
#[test]
fn unc_guest_path_is_rejected() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-unc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let output = registry.run_line("ls //server/share", &[]).expect("run");
    assert_ne!(output.exit_code, 0);
    let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
    assert!(stderr.contains("permission denied"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn crlf_script_runs_without_trailing_carriage_returns() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-crlf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("crlf.sh"), b"echo one\r\necho two\r\n").expect("write");
    let registry = registry(&dir);
    let output = registry.run_line("source crlf.sh", &[]).expect("run");
    assert_eq!(output.exit_code, 0);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout, "one\ntwo\n", "{stdout:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
