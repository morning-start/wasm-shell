//! Module size budget: components must not creep upward unnoticed.
//!
//! These are regression guards, not targets. When a module legitimately grows,
//! raise the number here in the same commit and say why in the message.

use std::path::PathBuf;

fn modules_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules")
}

/// (module, soft budget in bytes, note)
const BUDGETS: &[(&str, u64, &str)] = &[
    ("echo", 16 * 1024, "pure function, no WASI"),
    ("cat", 28 * 1024, "WASI filesystem, small implementation"),
    ("ls", 40 * 1024, "WASI filesystem + formatting"),
    // grep bundles moonbitlang/regexp, whose Unicode tables dominate the
    // data section (~114 KB alone). Budget reflects that dependency.
    ("grep", 240 * 1024, "WASI filesystem + full regexp engine"),
];

#[test]
fn modules_stay_within_budget() {
    let dir = modules_dir();
    let mut total = 0u64;
    let mut over = Vec::new();

    for (name, budget, note) in BUDGETS {
        let path = dir.join(format!("{name}/{name}.component.wasm"));
        if !path.is_file() {
            eprintln!("skipping {name}: not built");
            continue;
        }
        let size = std::fs::metadata(&path).expect("metadata").len();
        total += size;
        println!("{name:6} {size:>8} bytes  (budget {budget:>8})  {note}");
        if size > *budget {
            over.push(format!("{name}: {size} > {budget}"));
        }
    }

    println!("total: {total} bytes across {} modules", BUDGETS.len());
    assert!(over.is_empty(), "over budget: {}", over.join(", "));
}

#[test]
fn grep_bulk_is_the_regexp_dependency() {
    let dir = modules_dir();
    let grep = dir.join("grep/grep.component.wasm");
    let echo = dir.join("echo/echo.component.wasm");
    if !grep.is_file() || !echo.is_file() {
        eprintln!("skipping: build grep and echo first");
        return;
    }
    let grep_size = std::fs::metadata(&grep).expect("metadata").len();
    let echo_size = std::fs::metadata(&echo).expect("metadata").len();
    println!(
        "grep is {:.1}x echo; ~{:.0} KB of grep is regexp unicode data",
        grep_size as f64 / echo_size as f64,
        (grep_size - echo_size) as f64 / 1024.0
    );
    // grep carries a full regexp engine; if it ever drops below echo that
    // means the dependency silently disappeared.
    assert!(grep_size > echo_size);
}
