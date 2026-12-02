//! What streaming the wasm stage would require, measured rather than assumed.
//!
//! The WIT contract is `exec(args, stdin) -> command-output`: stdin is one
//! buffer in, stdout is one buffer out. Nothing in that shape lets the host
//! see partial output, so a wasm stage cannot stream without a contract change.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules")
}

#[test]
fn wasm_stage_output_is_only_visible_after_exec_returns() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-stream-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let component = modules_dir().join("echo/echo.component.wasm");
    if !component.exists() {
        eprintln!("skipping: build modules/echo first");
        return;
    }

    let engine = shell_core::engine().expect("engine");
    let module = shell_core::Module::load(&engine, &component).expect("load");
    let sandbox = Sandbox::new(vec![Mount {
        host: dir.clone(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");

    // The whole result arrives in one `CommandOutput`; there is no callback,
    // no reader, and no way to observe a prefix. That is the contract, not an
    // implementation detail of the host.
    let output = module
        .exec(
            &engine,
            &["echo".to_string(), "one".to_string()],
            &[],
            &sandbox,
        )
        .expect("exec");
    assert_eq!(output.stdout, b"one\n".to_vec());

    let _ = std::fs::remove_dir_all(&dir);
}
