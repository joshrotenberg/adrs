//! `--read-only` mode.

use super::*;

/// A client whose router registers only the read tools.
async fn setup_read_only_client() -> (McpClient, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    adrs_core::Repository::init(temp.path(), None, false).unwrap();
    let router = build_router_with_access(temp.path().to_path_buf(), true);
    let transport = ChannelTransport::new(router);
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    (client, temp)
}

#[tokio::test]
async fn test_read_only_tools_have_annotation() {
    let (client, _tmp) = setup_client(false).await;
    let tools = client.list_all_tools().await.unwrap();

    let read_only_names = [
        "list_adrs",
        "get_adr",
        "search_adrs",
        "get_repository_info",
        "get_related_adrs",
        "validate_adr",
        "get_adr_sections",
        "compare_adrs",
        "suggest_tags",
        "run_doctor",
        "export_adrs",
    ];

    for name in read_only_names {
        let tool = tools
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("tool {name} not found"));
        let annotations = tool
            .annotations
            .as_ref()
            .unwrap_or_else(|| panic!("tool {name} has no annotations"));
        assert!(
            annotations.is_read_only(),
            "tool {name} should be read-only"
        );
    }
}

#[tokio::test]
async fn test_instructions_give_workflow_and_note_read_only() {
    for read_only in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let router = build_router_with_access(temp.path().to_path_buf(), read_only);
        let client = McpClient::connect(ChannelTransport::new(router))
            .await
            .unwrap();
        let init = client.initialize("test-client", "1.0.0").await.unwrap();
        let text = init.instructions.unwrap();
        assert!(text.contains("supersedes"), "{text}");
        assert!(text.contains("get_repository_info"), "{text}");
        assert_eq!(text.contains("read-only"), read_only, "{text}");
        // Guidance, not a copy of every tool description.
        assert!(text.len() < 2500, "{} bytes", text.len());
    }
}

#[tokio::test]
async fn test_read_only_mode_registers_exactly_the_read_tools() {
    let (client, _tmp) = setup_read_only_client().await;
    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<_> = tools.iter().map(|tool| tool.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "compare_adrs",
            "export_adrs",
            "get_adr",
            "get_adr_sections",
            "get_related_adrs",
            "get_repository_info",
            "list_adrs",
            "list_templates",
            "run_doctor",
            "search_adrs",
            "suggest_tags",
            "validate_adr",
        ]
    );
}

#[tokio::test]
async fn test_default_mode_still_registers_every_tool() {
    let (client, _tmp) = setup_client(false).await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(
        tools.len(),
        19,
        "read-only mode must not change the default"
    );
}

#[tokio::test]
async fn test_read_only_mode_write_tools_do_not_exist() {
    // Omitted rather than registered-and-refused, so a client that cannot
    // deny tools locally never sees them at all.
    let (client, _tmp) = setup_read_only_client().await;
    for (tool, args) in [
        ("create_adr", json!({"title": "Must not be created"})),
        ("init_repository", json!({})),
        ("update_status", json!({"number": 1, "status": "accepted"})),
        (
            "bulk_update_status",
            json!({"numbers": [1], "status": "accepted"}),
        ),
    ] {
        let error = client
            .call_tool_text(tool, args)
            .await
            .expect_err("{tool} must not be registered in read-only mode");
        let message = error.to_string().to_lowercase();
        assert!(
            message.contains("unknown tool") || message.contains("not found"),
            "{tool}: expected an unknown-tool error, got: {error}"
        );
    }
}

#[tokio::test]
async fn test_read_only_mode_leaves_the_repository_untouched() {
    let (client, temp) = setup_read_only_client().await;
    let before = std::fs::read_dir(temp.path().join("doc/adr"))
        .unwrap()
        .count();
    let _ = client
        .call_tool_text("create_adr", json!({"title": "Must not be created"}))
        .await;
    let after = std::fs::read_dir(temp.path().join("doc/adr"))
        .unwrap()
        .count();
    assert_eq!(before, after, "read-only mode must not write any ADR");
}

#[tokio::test]
async fn test_read_tools_all_carry_the_read_only_hint() {
    // The `ro` token sets the annotation and decides registration, so a
    // tool surviving read-only mode without the hint means they drifted.
    let (client, _tmp) = setup_read_only_client().await;
    for tool in client.list_all_tools().await.unwrap() {
        assert!(
            tool.annotations.as_ref().is_some_and(|a| a.is_read_only()),
            "{} survived read-only mode without readOnlyHint",
            tool.name
        );
    }
}

#[tokio::test]
async fn test_read_only_error_does_not_suggest_init_repository() {
    let temp = tempfile::tempdir().unwrap();
    let router = build_router_with_access(temp.path().to_path_buf(), true);
    let client = McpClient::connect(ChannelTransport::new(router))
        .await
        .unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();

    let result = client.call_tool("list_adrs", json!({})).await.unwrap();
    assert!(result.is_error);
    assert!(
        result.all_text().contains("read-only"),
        "{}",
        result.all_text()
    );
    assert!(
        !result.all_text().contains("init_repository"),
        "{}",
        result.all_text()
    );
}
