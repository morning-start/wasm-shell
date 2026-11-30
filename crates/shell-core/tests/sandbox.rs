//! Sandbox root validation: fail before any module runs.

use std::fs;
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn sandbox_root_is_canonicalized() {
    let dir = temp_dir("sandbox-ok");
    let sandbox = shell_core::Sandbox::validated(&dir).expect("valid root");
    assert_eq!(sandbox.mounts.len(), 1);
    let mount = &sandbox.mounts[0];
    assert_eq!(mount.guest, ".");
    assert!(mount.host.is_absolute());
    assert_eq!(mount.host, dir.canonicalize().unwrap());
    assert_eq!(mount.access, shell_core::Access::ReadOnly);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sandbox_root_must_be_a_directory() {
    let dir = temp_dir("sandbox-file");
    let file = dir.join("not-a-dir");
    fs::write(&file, b"x").expect("write");

    assert!(shell_core::Sandbox::validated(&file).is_err());
    assert!(shell_core::Sandbox::validated(dir.join("missing")).is_err());
    let _ = fs::remove_dir_all(&dir);
}
