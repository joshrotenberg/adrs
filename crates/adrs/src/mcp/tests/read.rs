//! List, get, search, related, sections, compare and export.

use super::*;

/// Helper: create an initialized MCP client connected to a temp ADR repo.
/// Like [`setup_client`], but the repository is configured with a
/// non-default, nested ADR directory.
///
/// Every other fixture in this file runs against `doc/adr`. That
/// monoculture is why `init_repository` could delete a repository's config
/// and re-point it at the default without a single test noticing.
async fn setup_client_with_adr_dir(adr_dir: &str, ng: bool) -> (McpClient, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    adrs_core::Repository::init(temp.path(), Some(adr_dir.into()), ng).unwrap();
    let router = build_router(temp.path().to_path_buf());
    let transport = ChannelTransport::new(router);
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    (client, temp)
}

#[tokio::test]
async fn test_list_adrs_returns_initial_adr() {
    let (client, _tmp) = setup_client(false).await;
    let result = client.call_tool_text("list_adrs", json!({})).await.unwrap();

    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert_eq!(adrs.len(), 1);
    assert_eq!(adrs[0].number, 1);
    assert_eq!(adrs[0].status, "accepted");
}

#[tokio::test]
async fn test_get_adr_returns_content() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool_text("get_adr", json!({"number": 1}))
        .await
        .unwrap();

    let adr: AdrDetail = serde_json::from_str(&result).unwrap();
    assert_eq!(adr.number, 1);
    assert!(!adr.content.is_empty());
}

#[tokio::test]
async fn test_search_adrs() {
    let (client, _tmp) = setup_client(false).await;

    // Create an ADR with searchable content
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Adopt Kubernetes for deployment"}),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("search_adrs", json!({"query": "Kubernetes"}))
        .await
        .unwrap();

    let matches: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&result)
        .unwrap()["results"]
        .as_array()
        .unwrap()
        .clone();
    assert!(!matches.is_empty(), "search should find Kubernetes ADR");
    assert!(
        matches
            .iter()
            .any(|m| m["title"].as_str().unwrap().contains("Kubernetes"))
    );
}

#[tokio::test]
async fn test_get_adr_sections_madr_consequences_populated() {
    // Issue #338: get_adr with sections: true must map MADR `### Consequences`
    // (under `## Decision Outcome`) to the `consequences` field on read,
    // not leave it empty with the text folded into `decision`.
    let (client, tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use Redis for caching",
                "format": "madr",
                "context": "Context.",
                "decision": "Chosen option: \"Redis\", because it is fast."
            }),
        )
        .await
        .unwrap();

    let adr_path = tmp.path().join("doc/adr/0002-use-redis-for-caching.md");
    let rich_content = r#"---
number: 2
title: Use Redis for caching
date: 2026-01-15
status: proposed
---

## Context and Problem Statement

Context.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

Good, because it provides pub/sub.
"#;
    std::fs::write(&adr_path, rich_content).unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2, "sections": true}))
        .await
        .unwrap();
    let detail: AdrDetail = serde_json::from_str(&result).unwrap();
    let sections = detail.sections.unwrap();

    assert!(
        sections
            .consequences
            .contains("Good, because it provides pub/sub"),
        "consequences section should be populated, got: {:?}",
        sections.consequences
    );
    assert!(
        sections.decision.contains("Chosen option: \"Redis\""),
        "decision intro should be preserved, got: {:?}",
        sections.decision
    );
    assert!(
        !sections
            .decision
            .contains("Good, because it provides pub/sub"),
        "consequences text must not leak into decision, got: {:?}",
        sections.decision
    );
}

#[tokio::test]
async fn test_get_related_adrs_lists_a_supersede_once() {
    let (client, _tmp) = setup_client(true).await;
    client
        .call_tool_text("create_adr", json!({"title": "Use MySQL"}))
        .await
        .unwrap();
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Use Postgres", "supersedes": 2}),
        )
        .await
        .unwrap();

    for (number, other) in [(2, 3), (3, 2)] {
        let result = client
            .call_tool_text("get_related_adrs", json!({"number": number}))
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        let related: Vec<_> = value["related"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["number"] == other)
            .collect();
        assert_eq!(related.len(), 1, "ADR {number}: {result}");
        assert_eq!(
            related[0]["direction"], "outgoing",
            "ADR {number}: {result}"
        );
    }
}

#[tokio::test]
async fn test_get_repository_info() {
    let (client, _tmp) = setup_client(true).await;
    let result = client
        .call_tool_text("get_repository_info", json!({}))
        .await
        .unwrap();

    let info: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(info["mode"], "nextgen");
    assert!(info["adr_count"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn test_get_adr_leaves_sections_out_by_default() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool_text("get_adr", json!({"number": 1}))
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert!(value.get("sections").is_none(), "{value}");

    let result = client
        .call_tool_text("get_adr", json!({"number": 1, "sections": true}))
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert!(
        value["sections"]["decision"]
            .as_str()
            .unwrap()
            .contains("Architecture Decision Records"),
        "{value}"
    );
}

#[tokio::test]
async fn test_list_adrs_filter_by_status() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "Proposed ADR"}))
        .await
        .unwrap();

    // Filter for accepted (only the init ADR)
    let result = client
        .call_tool_text("list_adrs", json!({"status": "accepted"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert_eq!(adrs.len(), 1);
    assert_eq!(adrs[0].number, 1);

    // Filter for proposed (only the new one)
    let result = client
        .call_tool_text("list_adrs", json!({"status": "proposed"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert_eq!(adrs.len(), 1);
    assert_eq!(adrs[0].number, 2);
}

#[tokio::test]
async fn test_get_nonexistent_adr_returns_error() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool("get_adr", json!({"number": 999}))
        .await
        .unwrap();

    assert!(result.is_error);
}

#[tokio::test]
async fn test_list_adrs_filter_by_since() {
    let (client, _tmp) = setup_client(false).await;
    // Filter by a far-future date -- should return no ADRs
    let result = client
        .call_tool_text("list_adrs", json!({"since": "2099-01-01"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert_eq!(adrs.len(), 0, "no ADRs should be on or after 2099-01-01");
}

#[tokio::test]
async fn test_list_adrs_filter_by_until() {
    let (client, _tmp) = setup_client(false).await;
    // Filter by a past date -- the init ADR (today) should not appear
    let result = client
        .call_tool_text("list_adrs", json!({"until": "2000-01-01"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert_eq!(adrs.len(), 0, "no ADRs should be on or before 2000-01-01");
}

#[tokio::test]
async fn test_list_adrs_filter_by_decider() {
    let (client, _tmp) = setup_client(true).await;
    // Create an ADR with decision_makers via MADR format
    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use gRPC",
                "format": "madr",
                "decision_makers": ["Alice Smith", "Bob Jones"]
            }),
        )
        .await
        .unwrap();

    // Filter by decider "alice" -- should find the new ADR
    let result = client
        .call_tool_text("list_adrs", json!({"decider": "alice"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert!(
        adrs.iter().any(|a| a.number == 2),
        "should find ADR #2 with decider 'alice'"
    );

    // Filter by decider "charlie" -- should return empty
    let result = client
        .call_tool_text("list_adrs", json!({"decider": "charlie"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert_eq!(adrs.len(), 0, "no ADRs with decider 'charlie'");
}

#[tokio::test]
async fn test_list_adrs_invalid_since_date() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool("list_adrs", json!({"since": "not-a-date"}))
        .await
        .unwrap();
    assert!(result.is_error, "invalid since date should return an error");
}

#[tokio::test]
async fn test_search_adrs_case_sensitive() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use PostgreSQL for Database",
                "context": "PostgreSQL is the chosen database."
            }),
        )
        .await
        .unwrap();

    // Case-insensitive (default) -- should match
    let result = client
        .call_tool_text("search_adrs", json!({"query": "postgresql"}))
        .await
        .unwrap();
    let matches: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&result)
        .unwrap()["results"]
        .as_array()
        .unwrap()
        .clone();
    assert!(!matches.is_empty(), "case-insensitive search should match");

    // Case-sensitive, wrong case -- should NOT match
    let result = client
        .call_tool_text(
            "search_adrs",
            json!({"query": "postgresql", "case_sensitive": true}),
        )
        .await
        .unwrap();
    let matches: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&result)
        .unwrap()["results"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        matches.is_empty(),
        "case-sensitive search for 'postgresql' should not match 'PostgreSQL'"
    );

    // Case-sensitive, correct case -- should match
    let result = client
        .call_tool_text(
            "search_adrs",
            json!({"query": "PostgreSQL", "case_sensitive": true}),
        )
        .await
        .unwrap();
    let matches: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&result)
        .unwrap()["results"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        !matches.is_empty(),
        "case-sensitive search for 'PostgreSQL' should match"
    );
}

#[tokio::test]
async fn test_search_adrs_status_filter() {
    let (client, _tmp) = setup_client(false).await;

    // Init ADR is "Accepted", create a proposed one
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Proposed ADR about databases"}),
        )
        .await
        .unwrap();

    // Search with status=proposed -- should only find the proposed one
    let result = client
        .call_tool_text("search_adrs", json!({"query": "adr", "status": "proposed"}))
        .await
        .unwrap();
    let matches: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&result)
        .unwrap()["results"]
        .as_array()
        .unwrap()
        .clone();
    for m in &matches {
        assert_eq!(
            m["status"].as_str().unwrap().to_lowercase(),
            "proposed",
            "all search results should be proposed"
        );
    }
}

#[tokio::test]
async fn test_search_adrs_returns_snippets() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Snippet Test ADR",
                "context": "We need to evaluate the performance of the system under load.",
                "decision": "Use a load balancer for better performance.",
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("search_adrs", json!({"query": "performance"}))
        .await
        .unwrap();
    let matches: Vec<serde_json::Value> = serde_json::from_str::<serde_json::Value>(&result)
        .unwrap()["results"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        !matches.is_empty(),
        "should find ADR with 'performance' in it"
    );

    let first = &matches[0];
    let snippets = first["matches"].as_array().unwrap();
    assert!(
        !snippets.is_empty(),
        "should have at least one match snippet"
    );
    for s in snippets {
        assert!(
            s["section"].is_string(),
            "each snippet should have a section"
        );
        assert!(
            s["snippet"].is_string(),
            "each snippet should have a snippet"
        );
    }
}

#[tokio::test]
async fn test_list_and_search_page_with_offset_and_limit() {
    let (client, temp) = setup_client(false).await;
    let repo = adrs_core::Repository::open(temp.path()).unwrap();
    for title in ["Use Kafka", "Use Redis", "Use Postgres"] {
        repo.new_adr(title).unwrap();
    }

    let numbers = |text: String| -> Vec<u64> {
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let items = if value["adrs"].is_array() {
            &value["adrs"]
        } else {
            &value["results"]
        };
        items
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["number"].as_u64().unwrap())
            .collect()
    };
    let list = |args| {
        let client = &client;
        async move { numbers(client.call_tool_text("list_adrs", args).await.unwrap()) }
    };
    assert_eq!(list(json!({})).await, [1, 2, 3, 4]);
    assert_eq!(list(json!({"limit": 2})).await, [1, 2]);
    assert_eq!(list(json!({"offset": 2, "limit": 1})).await, [3]);
    assert!(list(json!({"offset": 10})).await.is_empty());

    let search = client
        .call_tool_text(
            "search_adrs",
            json!({"query": "use", "title_only": true, "offset": 1, "limit": 2}),
        )
        .await
        .unwrap();
    assert_eq!(numbers(search), [3, 4]);
}

#[tokio::test]
async fn test_search_matches_every_word_anywhere() {
    let (client, temp) = setup_client(true).await;
    let _ = &temp;
    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use Kafka for events",
                "decision": "Keep seven days of retention."
            }),
        )
        .await
        .unwrap();

    let hits = |query: &str| {
        let client = &client;
        let query = query.to_string();
        async move {
            let text = client
                .call_tool_text("search_adrs", json!({"query": query}))
                .await
                .unwrap();
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            value["results"].as_array().unwrap().len()
        }
    };
    assert_eq!(hits("kafka retention").await, 1);
    assert_eq!(hits("kafka postgres").await, 0);
}

#[tokio::test]
async fn test_export_adrs_all() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool_text("export_adrs", json!({}))
        .await
        .unwrap();

    let export: serde_json::Value = serde_json::from_str(&result).unwrap();
    let adrs = export["adrs"].as_array().unwrap();
    assert!(
        !adrs.is_empty(),
        "export should contain at least the init ADR"
    );
    assert!(adrs[0]["number"].is_number());
    assert!(adrs[0]["title"].is_string());
}

#[tokio::test]
async fn test_export_adrs_filtered_by_numbers() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "ADR Two"}))
        .await
        .unwrap();
    client
        .call_tool_text("create_adr", json!({"title": "ADR Three"}))
        .await
        .unwrap();

    // Export only ADR #2
    let result = client
        .call_tool_text("export_adrs", json!({"numbers": [2]}))
        .await
        .unwrap();

    let export: serde_json::Value = serde_json::from_str(&result).unwrap();
    let adrs = export["adrs"].as_array().unwrap();
    assert_eq!(adrs.len(), 1, "should export exactly 1 ADR");
    assert_eq!(adrs[0]["number"].as_u64().unwrap(), 2);
}

#[tokio::test]
async fn test_export_adrs_metadata_only() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "ADR with content",
                "context": "Some context here.",
                "decision": "Some decision here."
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("export_adrs", json!({"metadata_only": true}))
        .await
        .unwrap();

    let export: serde_json::Value = serde_json::from_str(&result).unwrap();
    let adrs = export["adrs"].as_array().unwrap();
    // Find ADR #2
    let adr2 = adrs
        .iter()
        .find(|a| a["number"].as_u64() == Some(2))
        .unwrap();
    // context, decision should be absent (null or not present) in metadata_only mode
    assert!(
        adr2.get("context").is_none() || adr2["context"].is_null(),
        "context should be absent in metadata_only mode"
    );
    assert!(
        adr2.get("decision").is_none() || adr2["decision"].is_null(),
        "decision should be absent in metadata_only mode"
    );
}

#[tokio::test]
async fn test_tool_surface_works_in_a_non_default_adr_dir() {
    // Drives the read and write tools against a nested, non-default
    // directory. All 56 other tool tests run through `setup_client`, which
    // hardcodes `doc/adr`, so nothing here was ever exercised outside the
    // default layout -- the gap that hid the init_repository data loss.
    let adr_dir = "docs/architecture/decisions";
    let (client, temp) = setup_client_with_adr_dir(adr_dir, true).await;
    let dir = temp.path().join(adr_dir);

    let created = client
        .call_tool_text("create_adr", json!({"title": "Use Redis"}))
        .await
        .unwrap();
    let created: serde_json::Value = serde_json::from_str(&created).unwrap();
    let number = created["number"].as_u64().expect("created ADR number") as u32;

    // The file must land in the configured directory, not the default.
    assert!(
        created["path"]
            .as_str()
            .expect("path")
            .starts_with("docs/architecture/decisions/"),
        "created ADR should live in the configured directory, got {}",
        created["path"]
    );
    assert!(
        !temp.path().join("doc/adr").exists(),
        "nothing should create the default directory"
    );

    let before = std::fs::read_dir(&dir).unwrap().count();

    client
        .call_tool_text("create_adr", json!({"title": "Use Postgres"}))
        .await
        .unwrap();
    client
        .call_tool_text(
            "update_status",
            json!({"number": number, "status": "accepted"}),
        )
        .await
        .unwrap();
    client
        .call_tool_text(
            "update_content",
            json!({"number": number, "context": "Traffic grew."}),
        )
        .await
        .unwrap();
    client
        .call_tool_text("update_tags", json!({"number": number, "tags": ["cache"]}))
        .await
        .unwrap();
    client
        .call_tool_text(
            "link_adrs",
            json!({"source": number, "target": number + 1, "link_type": "Relates to"}),
        )
        .await
        .unwrap();

    // Reads must see the writes, in the configured directory.
    let listed = client.call_tool_text("list_adrs", json!({})).await.unwrap();
    let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
    assert_eq!(
        listed["adrs"].as_array().map(Vec::len),
        Some(before + 1),
        "list_adrs should see both created ADRs: {listed}"
    );

    let got = client
        .call_tool_text("get_adr", json!({"number": number}))
        .await
        .unwrap();
    assert!(got.contains("Traffic grew."), "update_content not visible");

    let searched = client
        .call_tool_text("search_adrs", json!({"query": "Traffic"}))
        .await
        .unwrap();
    assert!(
        searched.contains(&number.to_string()),
        "search should find the updated ADR: {searched}"
    );

    let related = client
        .call_tool_text("get_related_adrs", json!({"number": number}))
        .await
        .unwrap();
    assert!(
        related.contains(&(number + 1).to_string()),
        "link should be visible: {related}"
    );

    let exported = client
        .call_tool_text("export_adrs", json!({}))
        .await
        .unwrap();
    assert!(exported.contains("Use Redis"), "export missed the ADR");

    let doctor = client
        .call_tool_text("run_doctor", json!({}))
        .await
        .unwrap();
    let doctor: serde_json::Value = serde_json::from_str(&doctor).unwrap();
    assert_eq!(
        doctor["issues"].as_array().map(Vec::len),
        Some(0),
        "a repository in a non-default directory should be healthy: {doctor}"
    );

    let info = client
        .call_tool_text("get_repository_info", json!({}))
        .await
        .unwrap();
    assert!(
        info.contains("decisions"),
        "repository info should report the configured directory: {info}"
    );

    // Still nothing at the default location, after every tool has run.
    assert!(!temp.path().join("doc/adr").exists());
}

#[tokio::test]
async fn test_list_and_search_refuse_an_unknown_status_filter() {
    let (client, _tmp) = setup_client(false).await;
    for (tool, args) in [
        ("list_adrs", json!({"status": "bogus"})),
        ("search_adrs", json!({"query": "record", "status": "bogus"})),
    ] {
        let result = client.call_tool(tool, args).await.unwrap();
        assert!(result.is_error, "{tool}: {}", result.all_text());
        assert!(result.all_text().contains("Unknown status filter 'bogus'"));
    }

    let result = client
        .call_tool("list_adrs", json!({"status": "Accepted"}))
        .await
        .unwrap();
    assert!(!result.is_error, "{}", result.all_text());
}

#[tokio::test]
async fn test_list_accepts_a_custom_status_used_in_the_repository() {
    let (client, tmp) = setup_client(false).await;
    let repo = adrs_core::Repository::open(tmp.path()).unwrap();
    repo.set_status(1, AdrStatus::Custom("Draft".to_string()), None)
        .unwrap();

    let result = client
        .call_tool("list_adrs", json!({"status": "draft"}))
        .await
        .unwrap();
    assert!(!result.is_error, "{}", result.all_text());
    assert!(result.all_text().contains("Record architecture decisions"));
}

#[tokio::test]
async fn test_status_filter_matches_spelling_and_case_variants() {
    let (client, tmp) = setup_client(true).await;
    client
        .call_tool_text("create_adr", json!({"title": "Second"}))
        .await
        .unwrap();
    let repo = adrs_core::Repository::open(tmp.path()).unwrap();
    repo.set_status(1, AdrStatus::Superseded, Some(2)).unwrap();
    repo.set_status(2, AdrStatus::Custom("Ébauche".to_string()), None)
        .unwrap();

    for (filter, title) in [
        ("superceded", "Record architecture decisions"),
        ("ébauche", "Second"),
    ] {
        let result = client
            .call_tool("list_adrs", json!({"status": filter}))
            .await
            .unwrap();
        assert!(!result.is_error, "{filter}: {}", result.all_text());
        assert!(
            result.all_text().contains(title),
            "{filter}: {}",
            result.all_text()
        );
    }
}

#[tokio::test]
async fn test_list_and_search_default_limit_reports_next_page() {
    let (client, temp) = setup_client(false).await;
    let repo = adrs_core::Repository::open(temp.path()).unwrap();
    for i in 0..55 {
        repo.new_adr(format!("Use cache layer {i}")).unwrap();
    }

    let list: serde_json::Value =
        serde_json::from_str(&client.call_tool_text("list_adrs", json!({})).await.unwrap())
            .unwrap();
    assert_eq!(list["total"], 56, "{list}");
    assert_eq!(list["adrs"].as_array().unwrap().len(), 50);
    assert_eq!(list["next_offset"], 50);

    let rest: serde_json::Value = serde_json::from_str(
        &client
            .call_tool_text("list_adrs", json!({"offset": 50}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(rest["adrs"].as_array().unwrap().len(), 6);
    assert!(rest["next_offset"].is_null(), "{rest}");

    let search: serde_json::Value = serde_json::from_str(
        &client
            .call_tool_text("search_adrs", json!({"query": "cache"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(search["total"], 55, "{search}");
    assert_eq!(search["results"].as_array().unwrap().len(), 50);
    assert_eq!(search["next_offset"], 50);
}
