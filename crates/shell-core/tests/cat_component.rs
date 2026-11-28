//! End-to-end check of the host <-> MoonBit contract.
//!
//! Requires `modules/cat/cat.component.wasm`; build it with
//! `scripts/build-module.ps1 cat` (or `.sh`). The test is skipped when the
//! artifact is absent so `cargo test` still works on a fresh checkout.

use std::path::PathBuf;

fn cat_component() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/cat/cat.component.wasm")
}

#[test]
fn moonbit_cat_receives_argv_and_returns_stdout() {
    let component = cat_component();
    if !component.exists() {
        eprintln!(
            "skipping: {} is missing; run scripts/build-module.ps1 cat",
            component.display()
        );
        return;
    }

    let engine = shell_core::engine().expect("engine");
    let output = shell_core::run(&engine, &component, &["hello.txt".to_string()]).expect("exec");

    assert_eq!(output.exit_code, 0);
    assert_eq!(output.stderr, "");
    // argv[0] is prepended by the host: ["cat", "hello.txt"] -> 2 args.
    assert_eq!(output.stdout, "cat (wasm) received 2 args\n");
}
