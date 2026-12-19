//! Resources, prompts and completion (#440), plus the tools added with
//! them: `list_templates`, and `create_adr`'s `status` and `link`.

use super::*;
use tower_mcp::protocol::CompletionReference;

async fn create(client: &McpClient, args: serde_json::Value) -> serde_json::Value {
    let text = client.call_tool_text("create_adr", args).await.unwrap();
    serde_json::from_str(&text).unwrap()
}

#[tokio::test]
async fn test_resources_list_index_and_adr_template() {
    let (client, _tmp) = setup_client(false).await;
    let resources = client.list_resources().await.unwrap().resources;
    let uris: Vec<_> = resources.iter().map(|r| r.uri.as_str()).collect();
    assert_eq!(uris, ["adr://index"]);

    let templates = client.list_resource_templates().await.unwrap();
    let patterns: Vec<_> = templates
        .resource_templates
        .iter()
        .map(|t| t.uri_template.as_str())
        .collect();
    assert_eq!(patterns, ["adr://{number}"]);
}

#[tokio::test]
async fn test_index_resource_lists_every_adr() {
    let (client, _tmp) = setup_client(false).await;
    create(&client, json!({"title": "Use PostgreSQL"})).await;

    let result = client.read_resource("adr://index").await.unwrap();
    let content = &result.contents[0];
    assert_eq!(content.mime_type.as_deref(), Some("text/markdown"));
    let text = content.text.as_deref().unwrap();
    assert!(
        text.contains("[1. Record architecture decisions](adr://1) (accepted)"),
        "{text}"
    );
    assert!(
        text.contains("[2. Use PostgreSQL](adr://2) (proposed)"),
        "{text}"
    );
}

#[tokio::test]
async fn test_adr_resource_is_the_markdown_file() {
    let (client, tmp) = setup_client(false).await;
    let result = client.read_resource("adr://1").await.unwrap();
    let content = &result.contents[0];
    assert_eq!(content.uri, "adr://1");
    assert_eq!(content.mime_type.as_deref(), Some("text/markdown"));
    let on_disk = std::fs::read_to_string(
        tmp.path()
            .join("doc/adr/0001-record-architecture-decisions.md"),
    )
    .unwrap();
    assert_eq!(content.text.as_deref(), Some(on_disk.as_str()));
}

#[tokio::test]
async fn test_missing_adr_resource_is_not_found() {
    let (client, _tmp) = setup_client(false).await;
    for uri in ["adr://99", "adr://abc"] {
        let err = client.read_resource(uri).await.unwrap_err().to_string();
        assert!(err.contains("Resource not found"), "{uri}: {err}");
    }
}

#[tokio::test]
async fn test_resources_are_served_read_only() {
    let temp = tempfile::tempdir().unwrap();
    Repository::init(temp.path(), None, false).unwrap();
    let router = build_router_with_access(temp.path().to_path_buf(), true);
    let client = McpClient::connect(ChannelTransport::new(router))
        .await
        .unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    let result = client.read_resource("adr://1").await.unwrap();
    assert!(
        result.contents[0]
            .text
            .as_deref()
            .unwrap()
            .contains("Record architecture decisions")
    );
}

#[tokio::test]
async fn test_adr_numbers_complete() {
    let (client, _tmp) = setup_client(false).await;
    for title in [
        "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten",
    ] {
        create(&client, json!({"title": title})).await;
    }
    let reference = CompletionReference::Resource {
        uri: "adr://{number}".to_string(),
    };
    let result = client
        .complete(reference.clone(), "number", "1")
        .await
        .unwrap();
    assert_eq!(result.completion.values, ["1", "10"]);
    let result = client.complete(reference, "number", "").await.unwrap();
    assert_eq!(result.completion.values.len(), 10);
}

#[tokio::test]
async fn test_prompts_listed_and_record_decision_left_out_read_only() {
    let (client, _tmp) = setup_client(false).await;
    let prompts = client.list_prompts().await.unwrap().prompts;
    let mut names: Vec<_> = prompts.iter().map(|p| p.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["check_against_adrs", "record_decision"]);

    let temp = tempfile::tempdir().unwrap();
    Repository::init(temp.path(), None, false).unwrap();
    let router = build_router_with_access(temp.path().to_path_buf(), true);
    let client = McpClient::connect(ChannelTransport::new(router))
        .await
        .unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    let prompts = client.list_prompts().await.unwrap().prompts;
    let names: Vec<_> = prompts.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["check_against_adrs"]);
}

#[tokio::test]
async fn test_prompts_carry_the_argument_and_workflow() {
    let (client, _tmp) = setup_client(false).await;
    let args = |k: &str, v: &str| Some([(k.to_string(), v.to_string())].into());

    let result = client
        .get_prompt(
            "record_decision",
            args("decision", "Use SQLite for the cache"),
        )
        .await
        .unwrap();
    let text = serde_json::to_string(&result.messages).unwrap();
    assert!(text.contains("Use SQLite for the cache"), "{text}");
    assert!(text.contains("search_adrs"), "{text}");
    assert!(text.contains("create_adr"), "{text}");

    let result = client
        .get_prompt("check_against_adrs", args("change", "Drop the cache"))
        .await
        .unwrap();
    let text = serde_json::to_string(&result.messages).unwrap();
    assert!(text.contains("Drop the cache"), "{text}");
    assert!(text.contains("superseded-by"), "{text}");
}

#[tokio::test]
async fn test_list_templates_without_format_lists_choices() {
    let (client, _tmp) = setup_client(false).await;
    let text = client
        .call_tool_text("list_templates", json!({}))
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["formats"].as_array().unwrap().len(), 2);
    assert_eq!(v["variants"].as_array().unwrap().len(), 4);
    assert!(v["configured"].is_object());
    assert!(v.get("template").is_none());
}

#[tokio::test]
async fn test_list_templates_shows_a_template() {
    let (client, _tmp) = setup_client(false).await;
    let text = client
        .call_tool_text(
            "list_templates",
            json!({"format": "madr", "variant": "minimal"}),
        )
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["template"]["format"], "madr");
    assert_eq!(v["template"]["variant"], "minimal");
    assert!(
        v["template"]["content"]
            .as_str()
            .unwrap()
            .contains("Considered Options")
    );

    let result = client
        .call_tool("list_templates", json!({"variant": "bare"}))
        .await
        .unwrap();
    assert!(result.is_error, "{}", result.all_text());
}

#[tokio::test]
async fn test_list_templates_works_without_a_repository() {
    let temp = tempfile::tempdir().unwrap();
    let router = build_router(temp.path().to_path_buf());
    let client = McpClient::connect(ChannelTransport::new(router))
        .await
        .unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    let text = client
        .call_tool_text("list_templates", json!({}))
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(v["configured"].is_null());
}

#[tokio::test]
async fn test_create_adr_with_status() {
    let (client, tmp) = setup_client(false).await;
    let created = create(&client, json!({"title": "Use Rust", "status": "accepted"})).await;
    assert_eq!(created["status"], "accepted");
    let repo = Repository::open(tmp.path()).unwrap();
    assert_eq!(repo.get(2).unwrap().status, AdrStatus::Accepted);
}

#[tokio::test]
async fn test_create_adr_refuses_superseded_or_unknown_status() {
    let (client, tmp) = setup_client(false).await;
    for status in ["superseded", "bogus"] {
        let result = client
            .call_tool("create_adr", json!({"title": "Nope", "status": status}))
            .await
            .unwrap();
        assert!(result.is_error, "{status}: {}", result.all_text());
    }
    let repo = Repository::open(tmp.path()).unwrap();
    assert_eq!(repo.list().unwrap().len(), 1, "nothing may be written");
}

#[tokio::test]
async fn test_create_adr_with_link_writes_both_sides() {
    let (client, tmp) = setup_client(false).await;
    create(
        &client,
        json!({"title": "Amend it", "link": {"target": 1, "link_type": "amends"}}),
    )
    .await;
    let repo = Repository::open(tmp.path()).unwrap();
    let new = repo.get(2).unwrap();
    assert!(
        new.links
            .iter()
            .any(|l| l.target == 1 && l.kind == LinkKind::Amends),
        "{:?}",
        new.links
    );
    let old = repo.get(1).unwrap();
    assert!(
        old.links
            .iter()
            .any(|l| l.target == 2 && l.kind == LinkKind::AmendedBy),
        "{:?}",
        old.links
    );
}

#[tokio::test]
async fn test_create_adr_refuses_bad_link() {
    let (client, tmp) = setup_client(false).await;
    for link in [
        json!({"target": 1, "link_type": "supersedes"}),
        json!({"target": 1, "link_type": "bogus"}),
        json!({"target": 99, "link_type": "relates-to"}),
    ] {
        let result = client
            .call_tool("create_adr", json!({"title": "Nope", "link": link}))
            .await
            .unwrap();
        assert!(result.is_error, "{link}: {}", result.all_text());
    }
    let repo = Repository::open(tmp.path()).unwrap();
    assert_eq!(repo.list().unwrap().len(), 1, "nothing may be written");
}
