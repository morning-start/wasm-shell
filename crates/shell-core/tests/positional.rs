//! Positional parameters: `$#`, `$@`, `$*`.

use std::path::PathBuf;

use shell_core::{Mount, Sandbox, Vars};

fn registry(root: &std::path::Path) -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: shell_core::Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn positional_count_and_join() {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    if !modules.join("echo/echo.component.wasm").exists() {
        eprintln!("skipping: build echo first");
        return;
    }
    let dir = std::env::temp_dir().join(format!("wasm-shell-pos-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);
    let vars = Vars::from_pairs([("1", "a"), ("2", "b")]);

    let output = registry
        .run_line_with("echo $#; echo $@; echo \"$*\"", &[], &vars)
        .expect("run");
    assert_eq!(output.stdout, b"2\na b\na b\n".to_vec());

    let output = registry
        .run_line_with("echo $#", &[], &Vars::default())
        .expect("run");
    assert_eq!(output.stdout, b"0\n".to_vec());
    let _ = std::fs::remove_dir_all(&dir);
}
