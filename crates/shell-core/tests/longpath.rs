//! Windows extended-length path support.

#[cfg(windows)]
#[test]
fn sandbox_accepts_paths_longer_than_max_path() {
    use std::fs;
    use std::path::PathBuf;

    use shell_core::{Access, Mount, Sandbox};

    let base = std::env::temp_dir();
    let mut deep = base.clone();
    for _ in 0..18 {
        deep.push("long-path-segment");
    }

    let extended = format!(r"\\?\{}", deep.display());
    fs::create_dir_all(&extended).expect("create deep dir");
    fs::write(format!("{extended}\\a.txt"), b"deep").expect("write deep file");

    let sandbox = Sandbox::new(vec![Mount {
        host: PathBuf::from(&deep),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox with long path");
    let resolved = sandbox.resolve_host("a.txt", false).expect("resolve");
    assert!(resolved.ends_with("a.txt"));

    let _ = fs::remove_dir_all(&extended);
}

#[cfg(not(windows))]
#[test]
fn long_path_test_is_windows_only() {}
