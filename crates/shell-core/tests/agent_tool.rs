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
