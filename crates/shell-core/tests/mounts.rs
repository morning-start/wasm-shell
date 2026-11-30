//! Multi-mount preopens and host-side path resolution.

use std::fs;
use std::path::{Path, PathBuf};

use shell_core::{Access, Mount, Sandbox};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wasm-shell-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn sandbox_with(root: &Path, extra: &[(PathBuf, &str, Access)]) -> Sandbox {
    let mut mounts = vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }];
    for (host, guest, access) in extra {
        mounts.push(Mount {
            host: host.clone(),
            guest: guest.to_string(),
            access: *access,
        });
    }
    Sandbox::new(mounts).expect("sandbox")
}

#[test]
fn resolve_host_matches_longest_mount() {
    let root = temp_dir("mount-root");
    let data = temp_dir("mount-data");
    fs::write(data.join("b.txt"), b"beta").expect("write");

    let sandbox = sandbox_with(&root, &[(data.clone(), "/data", Access::ReadOnly)]);

    let resolved = sandbox.resolve_host("/data/b.txt", false).expect("resolve");
    assert!(resolved.ends_with("b.txt"));
    assert!(resolved.starts_with(data.canonicalize().unwrap()));

    assert!(sandbox.resolve_host("/nope/x", false).is_err());
}

#[test]
fn resolve_host_rejects_escape_and_readonly_writes() {
    let root = temp_dir("mount-escape");
    let data = temp_dir("mount-escape-data");
    fs::write(data.join("b.txt"), b"beta").expect("write");
    let sibling = data.parent().unwrap().join("outside-mount-test.txt");
    fs::write(&sibling, b"secret").expect("write");

    let sandbox = sandbox_with(&root, &[(data.clone(), "/data", Access::ReadOnly)]);
    assert!(sandbox
        .resolve_host("/data/../outside-mount-test.txt", false)
        .is_err());
    assert!(sandbox.resolve_host("/data/new.txt", true).is_err());

    let _ = fs::remove_file(&sibling);
    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn sandbox_rejects_duplicate_overlapping_and_relative_guests() {
    let root = temp_dir("mount-invalid");
    let data = temp_dir("mount-invalid-data");

    let cwd = Mount {
        host: root.clone(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    };
    let duplicate = Mount {
        host: data.clone(),
        guest: "/data".to_string(),
        access: Access::ReadOnly,
    };
    assert!(Sandbox::new(vec![cwd.clone(), duplicate.clone(), duplicate.clone()]).is_err());

    let deeper = Mount {
        host: data.clone(),
        guest: "/data/sub".to_string(),
        access: Access::ReadOnly,
    };
    assert!(Sandbox::new(vec![cwd.clone(), duplicate, deeper]).is_err());

    let relative = Mount {
        host: data.clone(),
        guest: "data".to_string(),
        access: Access::ReadOnly,
    };
    assert!(Sandbox::new(vec![cwd, relative]).is_err());

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn modules_read_from_extra_mounts() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("cat/cat.component.wasm").exists()
        || !modules.join("ls/ls.component.wasm").exists()
    {
        eprintln!("skipping: build cat and ls first");
        return;
    }

    let root = temp_dir("mount-modules");
    let data = temp_dir("mount-modules-data");
    fs::write(data.join("b.txt"), b"beta\n").expect("write");

    let sandbox = sandbox_with(&root, &[(data.clone(), "/data", Access::ReadOnly)]);
    let engine = shell_core::engine().expect("engine");
    let registry = shell_core::Registry::discover(engine, modules, sandbox).expect("registry");

    let output = registry.run_line("cat /data/b.txt", &[]).expect("cat");
    assert_eq!(output.stdout, b"beta\n".to_vec());

    let output = registry.run_line("ls /data", &[]).expect("ls");
    assert_eq!(output.stdout, b"b.txt\n".to_vec());

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&data);
}
