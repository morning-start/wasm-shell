//! Agent tool bridge: same module implementation, different authorisation.

use std::collections::BTreeMap;
use std::path::PathBuf;

use shell_core::{
    agent, Access, Denial, Module, Mount, Sandbox, ToolInput, ToolOutcome, ToolPolicy,
};

fn modules(root: &std::path::Path) -> (wasmtime::Engine, BTreeMap<String, Module>, Sandbox) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let component = dir.join("cat/cat.component.wasm");
    if !component.is_file() {
        panic!("build modules/cat first");
    }
    let engine = shell_core::engine().expect("engine");
    let module = Module::load(&engine, &component).expect("load cat");
    let mut map = BTreeMap::new();
    map.insert("cat".to_string(), module);
    let sandbox = Sandbox::new(vec![Mount {
        host: root.to_path_buf(),
        guest: ".".to_string(),
        access: Access::ReadOnly,
    }])
    .expect("sandbox");
    (engine, map, sandbox)
}

#[test]
fn deny_by_default_refuses_every_tool() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-agent-deny-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("a.txt"), "hello").expect("write");
    let (engine, map, _sandbox) = modules(&dir);

    let policy = ToolPolicy::deny_all();
    let outcome = agent::call_tool(&engine, &map, "cat", &ToolInput::default(), &policy);
    assert_eq!(
        outcome,
        ToolOutcome::Denied(Denial::NotApproved("cat".to_string()))
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn approved_tool_runs_the_same_module_as_the_shell() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-agent-allow-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("a.txt"), "agent-ok").expect("write");
    let (engine, map, sandbox) = modules(&dir);

    let policy = ToolPolicy::deny_all().allow("cat", sandbox);
    let input = ToolInput {
        args: vec!["a.txt".to_string()],
        stdin: Vec::new(),
    };
    match agent::call_tool(&engine, &map, "cat", &input, &policy) {
        ToolOutcome::Ok { content_json } => {
            assert!(content_json.contains("agent-ok"), "{content_json}");
            assert!(content_json.contains("\"exitCode\":0"), "{content_json}");
        }
        other => panic!("expected success, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unknown_tool_is_denied_after_approval() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-agent-unknown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (engine, map, sandbox) = modules(&dir);
    let policy = ToolPolicy::deny_all().allow("nope", sandbox);
    let outcome = agent::call_tool(&engine, &map, "nope", &ToolInput::default(), &policy);
    assert_eq!(
        outcome,
        ToolOutcome::Denied(Denial::UnknownTool("nope".to_string()))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sandbox_still_bounds_an_approved_tool() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-agent-escape-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (engine, map, sandbox) = modules(&dir);
    let policy = ToolPolicy::deny_all().allow("cat", sandbox);
    let input = ToolInput {
        args: vec!["../outside.txt".to_string()],
        stdin: Vec::new(),
    };
    match agent::call_tool(&engine, &map, "cat", &input, &policy) {
        ToolOutcome::Ok { content_json } => {
            assert!(
                !content_json.contains("\"exitCode\":0"),
                "escaped the sandbox: {content_json}"
            );
        }
        ToolOutcome::Failed(message) => assert!(message.contains("permission denied"), "{message}"),
        other => panic!("unexpected {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tool_input_parses_and_rejects_unknown_fields() {
    let parsed = ToolInput::parse(r#"{"args":["a","b"],"stdin":"x"}"#).expect("parse");
    assert_eq!(parsed.args, vec!["a".to_string(), "b".to_string()]);
    assert_eq!(parsed.stdin, b"x".to_vec());
    assert_eq!(parsed.to_argv("cat"), vec!["cat", "a", "b"]);

    assert!(ToolInput::parse(r#"{"args":"nope"}"#).is_err());
    assert!(ToolInput::parse(r#"{"bogus":1}"#).is_err());
    assert!(ToolInput::parse("[]").is_err());
    assert_eq!(ToolInput::parse("  ").expect("blank"), ToolInput::default());

    // Windows argv quoting leaves the object wrapped in one lost pair of quotes.
    let mut quoted_blob = String::new();
    quoted_blob.push('"');
    quoted_blob.push_str("{\"args\":[\"hi\"]}");
    quoted_blob.push('"');
    let quoted = ToolInput::parse(&quoted_blob).expect("retry");
    assert_eq!(quoted.args, vec!["hi".to_string()]);
}
#[test]
fn tool_catalogue_and_outcome_json() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-agent-list-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("a.txt"), "catalogue-ok").expect("write");
    let (engine, map, sandbox) = modules(&dir);

    let catalogue = shell_core::list_tools(&engine, &map);
    assert_eq!(catalogue.len(), 1);
    assert_eq!(catalogue[0].name, "cat");
    assert!(catalogue[0].input_schema.contains("\"args\""));

    let policy = ToolPolicy::deny_all().allow("cat", sandbox);
    let input = ToolInput {
        args: vec!["a.txt".to_string()],
        stdin: Vec::new(),
    };
    let json = shell_core::outcome_json(&agent::call_tool(&engine, &map, "cat", &input, &policy));
    assert!(json.contains("\"ok\":true"), "{json}");
    assert!(json.contains("catalogue-ok"), "{json}");

    let denied = shell_core::outcome_json(&agent::call_tool(
        &engine,
        &map,
        "cat",
        &input,
        &ToolPolicy::deny_all(),
    ));
    assert!(denied.contains("\"ok\":false"), "{denied}");
    assert!(denied.contains("not approved"), "{denied}");

    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn capabilities_parse_and_narrow_the_sandbox() {
    let json = r#"{"name":"cat","version":"0.2.0","permissions":{"fs":{"read":["."],"write":[]},"env":[],"net":[],"clock":false,"random":false}}"#;
    let caps = shell_core::Capabilities::parse(json).expect("parse");
    assert_eq!(caps.name, "cat");
    assert_eq!(caps.read, vec![".".to_string()]);
    assert!(caps.write.is_empty());
    assert!(!caps.clock);

    // Typos must fail instead of silently widening the request.
    assert!(shell_core::Capabilities::parse(r#"{"permissions":{"fs":{"reed":["."]}}}"#).is_err());
    assert!(shell_core::Capabilities::parse(r#"{"bogus":1}"#).is_err());
    assert!(shell_core::Capabilities::parse(r#"{"permissions":{"env":"PATH"}}"#).is_err());
}

#[test]
fn undeclared_filesystem_access_is_removed() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-caps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let (_engine, _map, sandbox) = modules(&dir);

    let no_fs = shell_core::Capabilities::parse(r#"{"permissions":{}}"#).expect("parse");
    let narrowed = no_fs.narrow(&sandbox);
    assert!(
        narrowed.mounts.is_empty(),
        "module that asked for nothing still got {:?}",
        narrowed.mounts
    );

    let read_only =
        shell_core::Capabilities::parse(r#"{"permissions":{"fs":{"read":["."]}}}"#).expect("parse");
    let narrowed = read_only.narrow(&sandbox);
    assert_eq!(narrowed.mounts.len(), 1);
    assert_eq!(narrowed.mounts[0].access, Access::ReadOnly);

    let wants_write = shell_core::Capabilities::parse(r#"{"permissions":{"fs":{"write":["."]}}}"#)
        .expect("parse");
    let narrowed = wants_write.narrow(&sandbox);
    // The host sandbox is read-only, so a write request cannot upgrade it.
    assert_eq!(narrowed.mounts[0].access, Access::ReadOnly);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tool_set_keeps_declared_capabilities() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules");
    let engine = shell_core::engine().expect("engine");
    let tools = shell_core::load_tool_set(&engine, &dir).expect("load");
    let cat = tools.get("cat").expect("cat tool");
    let caps = cat
        .capabilities
        .as_ref()
        .expect("cat declares capabilities");
    assert_eq!(caps.name, "cat");
    assert_eq!(caps.read, vec![".".to_string()]);
}
#[test]
fn sha256_matches_known_vectors() {
    // FIPS 180-2 published digests.
    assert_eq!(
        shell_core::agent::sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        shell_core::agent::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        shell_core::agent::sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
}

#[test]
fn file_digest_matches_content() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-digest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join("payload.bin");
    std::fs::write(&path, b"abc").expect("write");
    assert_eq!(
        shell_core::agent::file_digest(&path).expect("digest"),
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn digest_mismatch_refuses_the_sidecar() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-mismatch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let component = dir.join("thing.component.wasm");
    std::fs::write(&component, b"not really wasm").expect("write");
    let sidecar = dir.join("capabilities.json");
    std::fs::write(
        &sidecar,
        r#"{"name":"thing","digest":"sha256:0000000000000000000000000000000000000000000000000000000000000000"}"#,
    )
    .expect("write sidecar");

    let err = shell_core::Capabilities::load(&component).expect_err("must refuse");
    assert!(err.to_string().contains("digest mismatch"), "{err}");

    // A digest that matches the bytes is accepted.
    let actual = shell_core::agent::file_digest(&component).expect("digest");
    std::fs::write(
        &sidecar,
        format!("{{\"name\":\"thing\",\"digest\":\"{actual}\"}}"),
    )
    .expect("rewrite sidecar");
    let caps = shell_core::Capabilities::load(&component)
        .expect("load")
        .expect("present");
    assert_eq!(caps.digest.as_deref(), Some(actual.as_str()));

    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn install_refuses_a_digest_mismatch() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-install-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/cat/cat.component.wasm");
    if !source.is_file() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let bogus = format!("sha256:{}", "0".repeat(64));
    let err = shell_core::install_component(&source, &dir, "cat", &bogus).expect_err("must refuse");
    assert!(err.to_string().contains("digest mismatch"), "{err}");
    assert!(
        !dir.join("cat/cat.component.wasm").exists(),
        "artifact landed anyway"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_copies_a_verified_component() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-install-ok-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/cat/cat.component.wasm");
    if !source.is_file() {
        eprintln!("skipping: build modules/cat first");
        return;
    }

    let digest = shell_core::agent::file_digest(&source).expect("digest");
    let installed = shell_core::install_component(&source, &dir, "cat", &digest).expect("install");
    assert_eq!(installed.name, "cat");
    assert!(installed.path.is_file());

    // The installed copy is byte-identical, so its digest still matches.
    assert_eq!(
        shell_core::agent::file_digest(&installed.path).expect("digest"),
        digest
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_rejects_path_like_names() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-install-name-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/cat/cat.component.wasm");
    if !source.is_file() {
        eprintln!("skipping: build modules/cat first");
        return;
    }
    let digest = shell_core::agent::file_digest(&source).expect("digest");
    let backslash = char::from(92);
    let mixed: String = ["a", &backslash.to_string(), "b"].concat();
    for bad in ["..", "a/b", mixed.as_str()] {
        let err = shell_core::install_component(&source, &dir, bad, &digest)
            .expect_err("must refuse path-like name");
        assert!(err.to_string().contains("invalid module name"), "{err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn embedded_capabilities_round_trip_and_win_over_sidecar() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-embed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/echo/echo.component.wasm");
    if !source.is_file() {
        eprintln!("skipping: build modules/echo first");
        return;
    }

    let component = dir.join("echo.component.wasm");
    std::fs::copy(&source, &component).expect("copy");
    let original_len = std::fs::metadata(&component).expect("meta").len();

    // A declaration that says "read everything".
    let declared = r#"{"name":"echo","permissions":{"fs":{"read":["*"]}}}"#;
    shell_core::agent::embed_capabilities(&component, declared).expect("embed");

    let grown = std::fs::metadata(&component).expect("meta").len();
    assert!(grown > original_len, "section was not appended");

    // The embedded declaration is found without any sidecar present.
    let caps = shell_core::Capabilities::load_embedded(&component)
        .expect("load")
        .expect("present");
    assert_eq!(caps.name, "echo");
    assert_eq!(caps.read, vec!["*".to_string()]);

    // The component still loads: appending did not corrupt it.
    let engine = shell_core::engine().expect("engine");
    shell_core::Module::load(&engine, &component).expect("still a valid component");

    // Re-embedding replaces rather than stacks.
    let tighter = r#"{"name":"echo","permissions":{"fs":{"read":["."]}}}"#;
    shell_core::agent::embed_capabilities(&component, tighter).expect("re-embed");
    let caps = shell_core::Capabilities::load_embedded(&component)
        .expect("load")
        .expect("present");
    assert_eq!(caps.read, vec![".".to_string()]);
    let twice = std::fs::metadata(&component).expect("meta").len();
    assert!(twice < grown + 128, "sections stacked: {twice} vs {grown}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn embedded_declaration_overrides_a_sidecar() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-embed-pri-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/echo/echo.component.wasm");
    if !source.is_file() {
        eprintln!("skipping: build modules/echo first");
        return;
    }
    let component = dir.join("echo.component.wasm");
    std::fs::copy(&source, &component).expect("copy");

    // Sidecar asks for nothing...
    std::fs::write(dir.join("capabilities.json"), r#"{"name":"echo"}"#).expect("sidecar");
    // ...but the component itself grants read access: the bytes win.
    shell_core::agent::embed_capabilities(
        &component,
        r#"{"name":"echo","permissions":{"fs":{"read":["."]}}}"#,
    )
    .expect("embed");

    let caps = shell_core::Capabilities::load_any(&component)
        .expect("load")
        .expect("present");
    assert_eq!(
        caps.read,
        vec![".".to_string()],
        "sidecar overrode embedded"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
#[test]
fn embedded_section_costs_only_its_own_bytes() {
    let dir = std::env::temp_dir().join(format!("wasm-shell-embed-cost-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/echo/echo.component.wasm");
    if !source.is_file() {
        eprintln!("skipping: build modules/echo first");
        return;
    }
    let component = dir.join("echo.component.wasm");
    std::fs::copy(&source, &component).expect("copy");
    let before = std::fs::metadata(&component).expect("meta").len();

    // A realistic declaration, the size cat actually carries in its sidecar.
    let json = r#"{"name":"echo","permissions":{"fs":{"read":["."],"write":[]},"env":[],"net":[],"clock":false,"random":false}}"#;
    shell_core::agent::embed_capabilities(&component, json).expect("embed");
    let after = std::fs::metadata(&component).expect("meta").len();

    let overhead = after - before;
    println!(
        "embedded declaration: {} bytes payload -> {overhead} bytes on disk",
        json.len()
    );
    // Section header + name + payload, with LEB overhead; should be tiny.
    assert!(
        overhead < json.len() as u64 + 64,
        "unexpected bloat: {overhead} bytes for {} bytes of JSON",
        json.len()
    );

    let _ = std::fs::remove_dir_all(&dir);
}
