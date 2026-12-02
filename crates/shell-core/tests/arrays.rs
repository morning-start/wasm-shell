//! Basic indexed arrays.

use std::path::PathBuf;

use shell_core::{Access, Mount, Sandbox};

fn registry(root: &std::path::Path) -> shell_core::Registry {
    let modules = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    let engine = shell_core::engine().expect("engine");
    shell_core::Registry::discover(engine, modules, sandbox).expect("registry")
}

#[test]
fn array_literal_and_expansions() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-array-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let registry = registry(&dir);

    let output = registry
        .run_line(
            "a=(one two); echo \"${a[0]}:${a[1]}:${#a[@]}:${a[@]}\"",
            &[],
        )
        .expect("run");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "one:two:2:one two\n"
    );

    let output = registry
        .run_line("a[2]=three; echo \"${a[2]}\"", &[])
        .expect("indexed assignment");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "three\n");

    let output = registry
        .run_line(
            "a=(one); a+=(two three); echo \"${a[1]}:${a[2]}:${#a[@]}\"",
            &[],
        )
        .expect("append");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "two:three:3\n");

    let output = registry
        .run_line("a=(one two three four); echo \"${a[@]:1:2}\"", &[])
        .expect("slice");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "two three\n");

    let output = registry
        .run_line("x=abcdef; echo \"${x:1:2}:${x:2}\"", &[])
        .expect("substring");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "bc:cdef\n");

    let output = registry
        .run_line("a=(one two three); echo \"${a[-1]}\"", &[])
        .expect("negative index");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "three\n");

    let output = registry
        .run_line("x=hello; echo \"${x^^}:${x^}:${x,,}\"", &[])
        .expect("case");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "HELLO:Hello:hello\n"
    );

    let output = registry
        .run_line("echo \"${UNSET:-fallback}:${x:+alt}\"", &[])
        .expect("default");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "fallback:\n");

    let output = registry
        .run_line("p=/a/b/c.txt; echo \"${p##*/}:${p%.*}\"", &[])
        .expect("glob trim");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "c.txt:/a/b/c\n");
    let output = registry
        .run_line("p=foobar; echo \"${p#foo}:${p%bar}\"", &[])
        .expect("trim");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "bar:foo\n");

    let output = registry
        .run_line("x=foo-bar-foo; echo \"${x/foo/X}:${x//foo/X}\"", &[])
        .expect("replace");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "X-bar-foo:X-bar-X\n"
    );

    let output = registry
        .run_line("x=abc123; echo \"${x%%[0-9]*}:${x#[a-z]*}\"", &[])
        .expect("class trim");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "abc:bc123\n");

    let output = registry
        .run_line("x=abc123; echo \"${x/[a-z]*/X}:${x//[a-z]/_}\"", &[])
        .expect("glob replace");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "X:___123\n");

    let _ = std::fs::remove_dir_all(&dir);
}
