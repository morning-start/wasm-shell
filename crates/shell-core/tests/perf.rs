//! Performance baseline: cold start, engine setup, and per-command overhead.
//!
//! These are measurements, not assertions: the test prints numbers and only
//! fails on things that must never regress to zero (a command that does not
//! run at all). Run with `cargo test -p shell-core --test perf -- --nocapture`
//! to see the table.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use shell_core::{Access, Mount, Sandbox, Session, Vars};

fn modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules")
}

fn registry(root: &std::path::Path) -> shell_core::Registry {
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules_dir(), sandbox)
        .expect("registry")
        .allow_native(true)
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

fn time<F: FnMut()>(rounds: usize, mut action: F) -> Duration {
    let mut samples = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let start = Instant::now();
        action();
        samples.push(start.elapsed());
    }
    median(samples)
}

fn micros(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000_000.0
}

#[test]
fn engine_creation_cost() {
    let mut samples = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let engine = shell_core::engine().expect("engine");
        drop(engine);
        samples.push(start.elapsed());
    }
    let median = median(samples);
    println!("engine() creation: {:.2} ms (median of 5)", median.as_secs_f64() * 1000.0);
    assert!(median < Duration::from_secs(2), "engine creation got very slow");
}

#[test]
fn module_discovery_and_call_cost() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-perf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    if !modules_dir().join("cat/cat.component.wasm").exists() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let discover = time(5, || {
        let registry = registry(&dir);
        drop(registry);
    });
    println!(
        "Registry::discover (4 modules): {:.2} ms",
        discover.as_secs_f64() * 1000.0
    );

    let registry = registry(&dir);
    let mut session = Session::new(&Vars::default());

    // Warm once so the first measurement is not dominated by lazy init.
    registry
        .run_line_in_session("echo warm", &[], &mut session)
        .expect("warm");

    let echo = time(20, || {
        registry
            .run_line_in_session("echo perf", &[], &mut session)
            .expect("echo");
    });
    println!("echo (wasm module) per call: {:.1} us", micros(echo));

    let native = time(20, || {
        registry
            .run_line_in_session("cmd /C ver", &[], &mut session)
            .expect("cmd");
    });
    println!("cmd /C ver (native) per call: {:.1} us", micros(native));

    let builtin = time(200, || {
        registry
            .run_line_in_session("true", &[], &mut session)
            .expect("true");
    });
    println!("true (builtin) per call: {:.1} us", micros(builtin));

    // The numbers above are informational; only sanity bounds are asserted.
    assert!(echo > Duration::ZERO);
    assert!(native > Duration::ZERO);
    assert!(
        builtin < echo,
        "a builtin should be cheaper than instantiating a wasm module"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
