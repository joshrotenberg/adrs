//! End-to-end test of `adrs mcp serve` over stdio.
#![cfg(feature = "mcp")]

mod common;

use assert_fs::TempDir;
use assert_fs::prelude::*;
use common::adrs;
use serde_json::{Value, json};

/// Send `requests` as JSON lines, close stdin, and return the responses by id.
fn exchange(dir: &TempDir, args: &[&str], requests: &[Value]) -> Vec<Value> {
    let input: String = requests.iter().map(|r| format!("{r}\n")).collect();
    let output = adrs()
        .current_dir(dir.path())
        .args(["mcp", "serve"])
        .args(args)
        .write_stdin(input)
        .timeout(std::time::Duration::from_secs(30))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn response(responses: &[Value], id: u64) -> &Value {
    responses
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("no response {id} in {responses:?}"))
}

fn handshake() -> Vec<Value> {
    vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "adrs-test", "version": "0"}
        }}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    ]
}

fn repo() -> TempDir {
    let temp = TempDir::new().unwrap();
    temp.child(".git").create_dir_all().unwrap();
    adrs()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success();
    temp
}

fn tool_names(list: &Value) -> Vec<String> {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn serve_answers_initialize_list_and_call() {
    let dir = repo();
    let mut requests = handshake();
    requests.push(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    requests.push(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "get_adr", "arguments": {"number": 1}}}));

    let responses = exchange(&dir, &[], &requests);

    let init = response(&responses, 1);
    assert_eq!(init["result"]["serverInfo"]["name"], "adrs");

    let names = tool_names(response(&responses, 2));
    for name in ["list_adrs", "get_adr", "create_adr", "update_status"] {
        assert!(
            names.iter().any(|n| n == name),
            "{name} missing from {names:?}"
        );
    }

    let call = response(&responses, 3);
    let text = call["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Record architecture decisions"), "{text}");
}

#[test]
fn serve_read_only_leaves_out_write_tools() {
    let dir = repo();
    let mut requests = handshake();
    requests.push(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));

    let responses = exchange(&dir, &["--read-only"], &requests);

    let names = tool_names(response(&responses, 2));
    assert!(names.iter().any(|n| n == "get_adr"), "{names:?}");
    for name in ["create_adr", "update_status"] {
        assert!(
            !names.iter().any(|n| n == name),
            "{name} offered in read-only mode"
        );
    }
}

#[test]
fn serve_runs_a_tool_called_without_arguments() {
    let dir = repo();
    let mut requests = handshake();
    requests.push(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
        "params": {"name": "run_doctor"}}));
    requests.push(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "get_repository_info", "arguments": null}}));

    let responses = exchange(&dir, &[], &requests);

    for id in [2, 3] {
        let reply = response(&responses, id);
        assert!(reply.get("error").is_none(), "{reply}");
        let result = &reply["result"];
        assert_ne!(result["isError"], true, "{result}");
        assert!(
            result["content"][0]["text"]
                .as_str()
                .is_some_and(|t| !t.is_empty()),
            "{result}"
        );
    }
}
