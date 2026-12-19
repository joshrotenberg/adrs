//! Server metadata: tool list, annotations, instructions, schemas.

use super::*;

#[tokio::test]
async fn test_initialize_returns_server_info() {
    let (client, _tmp) = setup_client(false).await;
    let info = client.server_info().await.unwrap();
    assert_eq!(info.server_info.name, "adrs");
    assert!(info.capabilities.tools.is_some());
}

#[tokio::test]
async fn test_list_tools_returns_all_19() {
    let (client, _tmp) = setup_client(false).await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 19, "expected 19 tools, got {}", tools.len());

    let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    assert!(names.contains(&"init_repository"));
    assert!(names.contains(&"list_adrs"));
    assert!(names.contains(&"get_adr"));
    assert!(names.contains(&"search_adrs"));
    assert!(names.contains(&"create_adr"));
    assert!(names.contains(&"update_status"));
    assert!(names.contains(&"link_adrs"));
    assert!(names.contains(&"update_content"));
    assert!(names.contains(&"update_tags"));
    assert!(names.contains(&"get_repository_info"));
    assert!(names.contains(&"get_related_adrs"));
    assert!(names.contains(&"validate_adr"));
    assert!(names.contains(&"get_adr_sections"));
    assert!(names.contains(&"compare_adrs"));
    assert!(names.contains(&"bulk_update_status"));
    assert!(names.contains(&"suggest_tags"));
    assert!(names.contains(&"run_doctor"));
    assert!(names.contains(&"export_adrs"));
    assert!(names.contains(&"list_templates"));
}

#[tokio::test]
async fn test_tools_have_titles_and_behaviour_hints() {
    let (client, _tmp) = setup_client(false).await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 19);

    // (name, read_only, destructive, idempotent)
    let writes = [
        ("init_repository", false, true),
        ("create_adr", false, false),
        ("update_status", true, true),
        ("link_adrs", false, true),
        ("update_content", true, true),
        ("update_tags", true, true),
        ("bulk_update_status", true, true),
    ];
    for tool in &tools {
        let a = tool.annotations.as_ref().unwrap();
        assert!(tool.title.is_some(), "{} has no title", tool.name);
        assert_eq!(a.title, tool.title, "{}", tool.name);
        assert_eq!(a.open_world_hint, Some(false), "{}", tool.name);
        match writes.iter().find(|w| w.0 == tool.name) {
            Some(&(_, destructive, idempotent)) => {
                assert_eq!(a.read_only_hint, Some(false), "{}", tool.name);
                assert_eq!(a.destructive_hint, Some(destructive), "{}", tool.name);
                assert_eq!(a.idempotent_hint, Some(idempotent), "{}", tool.name);
            }
            None => {
                assert_eq!(a.read_only_hint, Some(true), "{}", tool.name);
                assert_eq!(a.destructive_hint, Some(false), "{}", tool.name);
            }
        }
    }
}

#[tokio::test]
async fn test_closed_value_sets_are_schema_enums() {
    let (client, _tmp) = setup_client(false).await;
    let tools = client.list_all_tools().await.unwrap();
    let property = |tool: &str, prop: &str| {
        let t = tools.iter().find(|t| t.name == tool).unwrap();
        serde_json::to_value(&t.input_schema).unwrap()["properties"][prop].clone()
    };
    let statuses = json!([
        "proposed",
        "accepted",
        "deprecated",
        "superseded",
        "rejected"
    ]);
    assert_eq!(property("update_status", "status")["enum"], statuses);
    assert_eq!(property("bulk_update_status", "status")["enum"], statuses);
    assert_eq!(
        property("link_adrs", "link_type")["enum"],
        json!([
            "supersedes",
            "superseded-by",
            "amends",
            "amended-by",
            "relates-to"
        ])
    );
    assert_eq!(
        property("create_adr", "format")["enum"],
        json!(["nygard", "madr", null])
    );
    assert_eq!(
        property("create_adr", "variant")["enum"],
        json!(["full", "minimal", "bare", "bare-minimal", null])
    );
    // Filters still take custom statuses, so they stay free strings.
    assert!(property("list_adrs", "status").get("enum").is_none());
}

#[tokio::test]
async fn test_update_content_tool_description_requires_body_field() {
    let (client, _tmp) = setup_client(false).await;
    let tools = client.list_all_tools().await.unwrap();
    let update_content = tools
        .iter()
        .find(|t| t.name == "update_content")
        .expect("update_content tool");
    let desc = update_content.description.as_deref().unwrap_or("");
    assert!(
        desc.contains("At least one must be provided"),
        "tools/list description must state the body-field requirement: {desc}"
    );
}

#[tokio::test]
async fn test_ping() {
    let (client, _tmp) = setup_client(false).await;
    client.ping().await.unwrap();
}

#[tokio::test]
async fn test_unknown_arguments_are_refused() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool("get_adr", json!({"number": 1, "bogus": 1}))
        .await
        .unwrap();
    assert!(result.is_error, "{}", result.all_text());
    assert!(result.all_text().contains("bogus"), "{}", result.all_text());
}

#[tokio::test]
async fn test_tools_without_parameters_refuse_unknown_arguments() {
    let (client, _tmp) = setup_client(false).await;
    for tool in ["get_repository_info", "run_doctor"] {
        let result = client.call_tool(tool, json!({"bogus": 1})).await.unwrap();
        assert!(result.is_error, "{tool}: {}", result.all_text());
        let result = client.call_tool(tool, json!({})).await.unwrap();
        assert!(!result.is_error, "{tool}: {}", result.all_text());
    }
}
