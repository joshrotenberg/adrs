//! Status, content, tag and link edits.

use super::*;

#[tokio::test]
async fn test_update_status() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "Use Redis"}))
        .await
        .unwrap();

    let result = client
        .call_tool_text("update_status", json!({"number": 2, "status": "accepted"}))
        .await
        .unwrap();

    let updated: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(updated["new_status"], "accepted");

    // Verify via get
    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();
    assert_eq!(adr.status, "accepted");
}

#[tokio::test]
async fn test_link_adrs() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "Use MySQL"}))
        .await
        .unwrap();
    client
        .call_tool_text("create_adr", json!({"title": "Use PostgreSQL"}))
        .await
        .unwrap();

    let result = client
        .call_tool_text(
            "link_adrs",
            json!({"source": 3, "target": 2, "link_type": "Supersedes"}),
        )
        .await
        .unwrap();
    assert!(result.contains("\"supersedes\""), "{result}");
    assert!(result.contains("superseded-by"), "{result}");

    // Verify the link via get_related_adrs
    let result = client
        .call_tool_text("get_related_adrs", json!({"number": 3}))
        .await
        .unwrap();
    let related: serde_json::Value = serde_json::from_str(&result).unwrap();
    let links = related["related"].as_array().unwrap();
    assert!(
        links.iter().any(|l| l["direction"] == "outgoing"),
        "expected outgoing link"
    );
}

#[tokio::test]
async fn test_update_content() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "Use Docker"}))
        .await
        .unwrap();

    client
        .call_tool_text(
            "update_content",
            json!({
                "number": 2,
                "context": "We need containerization.",
                "decision": "Use Docker."
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2, "sections": true}))
        .await
        .unwrap();
    let sections = serde_json::from_str::<AdrDetail>(&result)
        .unwrap()
        .sections
        .unwrap();
    assert!(sections.context.contains("containerization"));
    assert!(sections.decision.contains("Docker"));
}

#[tokio::test]
async fn test_update_content_warns_on_settled_decision() {
    let (client, _tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "Use Postgres"}))
        .await
        .unwrap();

    // Proposed: decision rewrites are normal drafting, no warning.
    let result = client
        .call_tool_text(
            "update_content",
            json!({"number": 2, "decision": "We will use Postgres."}),
        )
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert!(value.get("warnings").is_none(), "{result}");

    for status in ["accepted", "superseded", "deprecated", "rejected"] {
        client
            .call_tool_text("update_status", json!({"number": 2, "status": status}))
            .await
            .unwrap();

        // Context-only edits stay quiet on any status.
        let result = client
            .call_tool_text(
                "update_content",
                json!({"number": 2, "context": "We need a database."}),
            )
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert!(value.get("warnings").is_none(), "{status}: {result}");

        let result = client
            .call_tool_text(
                "update_content",
                json!({"number": 2, "decision": "We will use MySQL instead."}),
            )
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&result).unwrap();
        let warnings = value["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1, "{status}: {result}");
        let warning = warnings[0].as_str().unwrap();
        assert!(warning.contains(status), "{status}: {warning}");
        assert!(warning.contains("supersedes: 2"), "{status}: {warning}");
    }
}

#[tokio::test]
async fn test_update_content_rejects_empty_body_patch() {
    // update_content with only `number` (no context/decision/consequences)
    // must error, not silently no-op.
    let (client, _tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "Empty patch target"}))
        .await
        .unwrap();

    let result = client
        .call_tool("update_content", json!({"number": 2}))
        .await
        .unwrap();
    assert!(
        result.is_error,
        "empty update_content must reject: {:?}",
        result
    );
    let text = format!("{:?}", result);
    assert!(
        text.contains("At least one of context, decision, or consequences")
            || text.contains("must be provided"),
        "error should mention required body fields: {text}"
    );
}

#[tokio::test]
async fn test_update_content_fills_madr_sections() {
    let (client, tmp) = setup_client(true).await;
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Pick a queue", "format": "madr", "decision": "Use SQS."}),
        )
        .await
        .unwrap();
    client
            .call_tool_text(
                "update_content",
                json!({
                    "number": 2,
                    "considered_options": [{"title": "SQS", "pros": ["managed"]}, {"title": "RabbitMQ"}],
                    "confirmation": "Architecture review."
                }),
            )
            .await
            .unwrap();
    let content = madr_file(&tmp, 2);
    assert!(content.contains("Use SQS."), "{content}");
    assert!(content.contains("* SQS\n* RabbitMQ"), "{content}");
    assert!(
        content.contains("### SQS\n\n* Good, because managed"),
        "{content}"
    );
    assert!(content.contains("Architecture review."), "{content}");
    // Untouched optional sections keep their template text.
    assert!(content.contains("## More Information\n\n{"), "{content}");

    // A Nygard ADR has no MADR sections.
    let result = client
        .call_tool(
            "update_content",
            json!({"number": 1, "confirmation": "Review"}),
        )
        .await
        .unwrap();
    assert!(result.is_error, "{}", result.all_text());
    assert!(
        result.all_text().contains("Confirmation"),
        "{}",
        result.all_text()
    );
}

#[tokio::test]
async fn test_update_content_madr_preserves_decision() {
    // MADR 4.0.0 ADRs must not be re-rendered as Nygard/adr-tools on update_content.
    let (client, _tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use Redis for caching",
                "format": "madr",
                "context": "Original context about caching needs.",
                "decision": "Chosen option: \"Redis\", because it is fast."
            }),
        )
        .await
        .unwrap();

    client
        .call_tool_text(
            "update_content",
            json!({
                "number": 2,
                "context": "Updated context text."
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();

    assert!(
        adr.content.contains("Updated context text."),
        "context should be updated, got:\n{}",
        adr.content
    );
    assert!(
        adr.content.contains("Chosen option: \"Redis\""),
        "decision should be preserved, got:\n{}",
        adr.content
    );
    assert!(
        adr.content.contains("Context and Problem Statement"),
        "MADR 4.0.0 heading should be preserved, got:\n{}",
        adr.content
    );
    assert!(
        adr.content.contains("Decision Outcome"),
        "MADR 4.0.0 heading should be preserved, got:\n{}",
        adr.content
    );
    assert!(
        !adr.content
            .contains("What is the change that we're proposing"),
        "Nygard/adr-tools placeholder should not appear, got:\n{}",
        adr.content
    );
}

#[tokio::test]
async fn test_update_content_madr_preserves_h3_subsections() {
    let (client, tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use Redis for caching",
                "format": "madr",
                "context": "Original context.",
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

Original context.

## Decision Outcome

Chosen option: "Redis", because it is fast.

### Consequences

* Good, because it provides pub/sub
* Bad, because it needs memory

### Confirmation

We will confirm via load tests.
"#;
    std::fs::write(&adr_path, rich_content).unwrap();

    client
        .call_tool_text(
            "update_content",
            json!({
                "number": 2,
                "context": "Updated context text."
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();

    assert!(adr.content.contains("Updated context text."));
    assert!(adr.content.contains("### Consequences"));
    assert!(adr.content.contains("* Good, because it provides pub/sub"));
    assert!(adr.content.contains("* Bad, because it needs memory"));
    assert!(adr.content.contains("### Confirmation"));
    assert!(adr.content.contains("We will confirm via load tests."));
}

#[tokio::test]
async fn test_update_content_madr_consequences_only() {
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

* Old consequence
"#;
    std::fs::write(&adr_path, rich_content).unwrap();

    client
        .call_tool_text(
            "update_content",
            json!({
                "number": 2,
                "consequences": "* New consequence"
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();

    assert!(
        adr.content
            .contains("Chosen option: \"Redis\", because it is fast.")
    );
    assert!(adr.content.contains("* New consequence"));
    assert!(!adr.content.contains("* Old consequence"));
}

#[tokio::test]
async fn test_update_content_nygard_consequences_only() {
    // Nygard ADRs use top-level ## Consequences; consequences-only updates must
    // patch that H2 and leave ## Decision untouched (no MADR ### injection).
    let (client, tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use Redis for caching",
                "context": "Context.",
                "decision": "Original decision."
            }),
        )
        .await
        .unwrap();

    let adr_path = tmp.path().join("doc/adr/0002-use-redis-for-caching.md");
    let content = r#"---
number: 2
title: Use Redis for caching
date: 2026-01-15
status: proposed
---

## Context

Context.

## Decision

Original decision.

## Consequences

* Old item
"#;
    std::fs::write(&adr_path, content).unwrap();

    client
        .call_tool_text(
            "update_content",
            json!({
                "number": 2,
                "consequences": "* New item"
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();

    assert!(adr.content.contains("Original decision."));
    assert!(adr.content.contains("## Consequences"));
    assert!(adr.content.contains("* New item"));
    assert!(!adr.content.contains("* Old item"));
    assert!(
        !adr.content.contains("### Consequences"),
        "Nygard ADR should not get MADR ### Consequences under Decision, got:\n{}",
        adr.content
    );
}

#[tokio::test]
async fn test_update_status_madr_preserves_rich_body() {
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

* Good item

### Confirmation

Confirm via tests.
"#;
    std::fs::write(&adr_path, rich_content).unwrap();

    client
        .call_tool_text("update_status", json!({"number": 2, "status": "accepted"}))
        .await
        .unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();

    assert!(
        adr.content.contains("status: accepted") || adr.status.eq_ignore_ascii_case("accepted")
    );
    assert!(adr.content.contains("### Consequences"));
    assert!(adr.content.contains("* Good item"));
    assert!(adr.content.contains("### Confirmation"));
    assert!(adr.content.contains("Confirm via tests."));
}

#[tokio::test]
async fn test_update_tags_ng_mode() {
    let (client, _tmp) = setup_client(true).await;

    client
        .call_tool_text("create_adr", json!({"title": "Use gRPC"}))
        .await
        .unwrap();

    client
        .call_tool_text(
            "update_tags",
            json!({"number": 2, "tags": ["api", "networking"]}),
        )
        .await
        .unwrap();

    // Verify tags via list with filter
    let result = client
        .call_tool_text("list_adrs", json!({"tag": "api"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert!(adrs.iter().any(|a| a.number == 2));
}

#[tokio::test]
async fn test_update_tags_merges_case_variants() {
    let (client, _tmp) = setup_client(true).await;
    client
        .call_tool_text("create_adr", json!({"title": "Use Redis"}))
        .await
        .unwrap();
    client
        .call_tool_text("update_tags", json!({"number": 2, "tags": ["caching"]}))
        .await
        .unwrap();

    let result = client
        .call_tool_text(
            "update_tags",
            json!({"number": 2, "tags": ["performance", "Caching"]}),
        )
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["tags"], json!(["caching", "performance"]), "{result}");

    let result = client
        .call_tool_text(
            "update_tags",
            json!({"number": 2, "tags": ["API", "api", "Api"], "replace": true}),
        )
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["tags"], json!(["API"]), "{result}");
}

#[tokio::test]
async fn test_link_adrs_self_link_error_text() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool(
            "link_adrs",
            json!({"source": 1, "target": 1, "link_type": "relates-to"}),
        )
        .await
        .unwrap();
    assert!(result.is_error);
    let text = result.all_text();
    assert!(text.contains("cannot be linked to itself"), "{text}");
    assert!(!text.contains("format"), "{text}");
}

#[tokio::test]
async fn test_rejected_status_is_consistent() {
    // #484: rejected ADRs written through MCP must not trip doctor, must be
    // counted, and must read back with the same casing as built-ins.
    let (client, tmp) = setup_client(true).await;
    client
        .call_tool_text("create_adr", json!({"title": "Adopt GraphQL"}))
        .await
        .unwrap();
    client
        .call_tool_text("update_status", json!({"number": 2, "status": "rejected"}))
        .await
        .unwrap();

    let result = client
        .call_tool_text("run_doctor", json!({}))
        .await
        .unwrap();
    assert!(!result.contains("status-mismatch"), "{result}");

    let info: serde_json::Value = serde_json::from_str(
        &client
            .call_tool_text("get_repository_info", json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(info["statuses"]["rejected"], 1, "{info}");
    assert_eq!(info["statuses"]["other"], 0, "{info}");

    let list = client.call_tool_text("list_adrs", json!({})).await.unwrap();
    assert!(list.contains("\"rejected\""), "{list}");

    // The CLI path (`adrs status 2 rejected`) parses to the same status.
    let repo = Repository::open(tmp.path()).unwrap();
    repo.set_status(2, "rejected".parse().unwrap(), None)
        .unwrap();
    let result = client
        .call_tool_text("run_doctor", json!({}))
        .await
        .unwrap();
    assert!(!result.contains("status-mismatch"), "{result}");
    let list = client.call_tool_text("list_adrs", json!({})).await.unwrap();
    assert!(list.contains("\"rejected\""), "{list}");
}

#[tokio::test]
async fn test_bulk_update_status() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "ADR A"}))
        .await
        .unwrap();
    client
        .call_tool_text("create_adr", json!({"title": "ADR B"}))
        .await
        .unwrap();

    let result = client
        .call_tool_text(
            "bulk_update_status",
            json!({"numbers": [2, 3], "status": "accepted"}),
        )
        .await
        .unwrap();

    let bulk: BulkUpdateResult = serde_json::from_str(&result).unwrap();
    assert_eq!(bulk.updated.len(), 2);
    assert!(bulk.failed.is_empty());
}

#[tokio::test]
async fn test_update_tags_compatible_mode_error() {
    // setup_client(false) creates a compatible (non-NG) repo
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "ADR for tags test"}))
        .await
        .unwrap();

    let result = client
        .call_tool(
            "update_tags",
            json!({"number": 2, "tags": ["architecture"]}),
        )
        .await
        .unwrap();

    assert!(
        result.is_error,
        "update_tags should fail in compatible (non-NG) mode"
    );
}

#[tokio::test]
async fn test_update_status_rejects_invalid() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "Test ADR"}))
        .await
        .unwrap();

    let result = client
        .call_tool("update_status", json!({"number": 2, "status": "banana"}))
        .await
        .unwrap();

    assert!(
        result.is_error,
        "update_status should reject unknown status 'banana'"
    );
}

#[tokio::test]
async fn test_link_adrs_rejects_invalid_link_type() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "ADR A"}))
        .await
        .unwrap();
    client
        .call_tool_text("create_adr", json!({"title": "ADR B"}))
        .await
        .unwrap();

    let result = client
        .call_tool(
            "link_adrs",
            json!({"source": 2, "target": 3, "link_type": "banana"}),
        )
        .await
        .unwrap();

    assert!(
        result.is_error,
        "link_adrs should reject unknown link_type 'banana'"
    );
}

#[tokio::test]
async fn test_bulk_update_status_rejects_invalid() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "ADR A"}))
        .await
        .unwrap();

    let result = client
        .call_tool(
            "bulk_update_status",
            json!({"numbers": [2], "status": "banana"}),
        )
        .await
        .unwrap();

    assert!(
        result.is_error,
        "bulk_update_status should reject unknown status 'banana'"
    );
}

#[tokio::test]
async fn test_link_adrs_is_idempotent_and_refuses_self_link() {
    let (client, tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "Two"}))
        .await
        .unwrap();

    for _ in 0..2 {
        let result = client
            .call_tool(
                "link_adrs",
                json!({"source": 2, "target": 1, "link_type": "amends"}),
            )
            .await
            .unwrap();
        assert!(!result.is_error, "{}", result.all_text());
    }
    let content = std::fs::read_to_string(tmp.path().join("doc/adr/0002-two.md")).unwrap();
    assert_eq!(content.matches("Amends [1.").count(), 1, "{content}");

    let result = client
        .call_tool(
            "link_adrs",
            json!({"source": 2, "target": 2, "link_type": "amends"}),
        )
        .await
        .unwrap();
    assert!(result.is_error);
    assert!(
        result.all_text().contains("itself"),
        "{}",
        result.all_text()
    );
}

#[tokio::test]
async fn test_update_status_accepts_rejected() {
    let (client, _tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "Use Redis"}))
        .await
        .unwrap();

    let result = client
        .call_tool_text("update_status", json!({"number": 2, "status": "rejected"}))
        .await
        .unwrap();
    let updated: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(updated["new_status"], "rejected");

    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();
    assert_eq!(adr.status, "rejected");

    let result = client
        .call_tool_text(
            "bulk_update_status",
            json!({"numbers": [1, 2], "status": "REJECTED"}),
        )
        .await
        .unwrap();
    assert!(result.contains("rejected"), "{result}");
}

#[tokio::test]
async fn test_update_status_error_lists_rejected() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool("update_status", json!({"number": 1, "status": "banana"}))
        .await
        .unwrap();
    assert!(result.is_error);
    assert!(
        result.all_text().contains("rejected"),
        "{}",
        result.all_text()
    );
}

#[tokio::test]
async fn test_update_status_leaving_superseded_takes_effect() {
    for ng in [false, true] {
        let (client, tmp) = setup_client(ng).await;
        client
            .call_tool_text("create_adr", json!({"title": "Old"}))
            .await
            .unwrap();
        client
            .call_tool_text("create_adr", json!({"title": "New", "supersedes": 2}))
            .await
            .unwrap();

        client
            .call_tool_text("update_status", json!({"number": 2, "status": "accepted"}))
            .await
            .unwrap();

        let result = client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap();
        let adr: AdrDetail = serde_json::from_str(&result).unwrap();
        assert_eq!(adr.status, "accepted", "ng={ng}");
        let content = std::fs::read_to_string(tmp.path().join("doc/adr/0002-old.md")).unwrap();
        assert!(
            !content.to_lowercase().contains("superseded"),
            "ng={ng}: stale supersession left behind:\n{content}"
        );
    }
}

#[tokio::test]
async fn test_update_status_superseded_by_requires_superseded() {
    let (client, _tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "A"}))
        .await
        .unwrap();
    let result = client
        .call_tool(
            "update_status",
            json!({"number": 1, "status": "accepted", "superseded_by": 2}),
        )
        .await
        .unwrap();
    assert!(result.is_error);
    assert!(result.all_text().contains("superseded_by"));
}

#[tokio::test]
async fn test_edits_refuse_a_duplicated_number() {
    let (client, tmp) = setup_client(false).await;
    let adr_dir = tmp.path().join("doc/adr");
    let original = std::fs::read_dir(&adr_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .next()
        .unwrap();
    let copy = adr_dir.join("0001-copy.md");
    std::fs::copy(&original, &copy).unwrap();
    let before = (
        std::fs::read_to_string(&original).unwrap(),
        std::fs::read_to_string(&copy).unwrap(),
    );

    for (tool, args) in [
        (
            "update_status",
            json!({"number": 1, "status": "deprecated"}),
        ),
        (
            "bulk_update_status",
            json!({"numbers": [1], "status": "deprecated"}),
        ),
        (
            "update_content",
            json!({"number": 1, "decision": "Changed."}),
        ),
    ] {
        let result = client.call_tool(tool, args).await.unwrap();
        let text = result.all_text();
        assert!(
            text.contains("used by more than one file"),
            "{tool}: {text}"
        );
    }

    let after = (
        std::fs::read_to_string(&original).unwrap(),
        std::fs::read_to_string(&copy).unwrap(),
    );
    assert_eq!(before, after, "a file changed");
}

#[tokio::test]
async fn test_superseded_by_refuses_a_duplicated_number() {
    let (client, tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "Second"}))
        .await
        .unwrap();
    let adr_dir = tmp.path().join("doc/adr");
    std::fs::copy(adr_dir.join("0002-second.md"), adr_dir.join("0002-copy.md")).unwrap();

    for (tool, args) in [
        (
            "update_status",
            json!({"number": 1, "status": "superseded", "superseded_by": 2}),
        ),
        (
            "bulk_update_status",
            json!({"numbers": [1], "status": "superseded", "superseded_by": 2}),
        ),
    ] {
        let result = client.call_tool(tool, args).await.unwrap();
        assert!(
            result.all_text().contains("used by more than one file"),
            "{tool}: {}",
            result.all_text()
        );
    }
    let copy = std::fs::read_to_string(adr_dir.join("0002-copy.md")).unwrap();
    assert!(!copy.contains("Supersedes"), "{copy}");
}

#[tokio::test]
async fn test_links_and_supersession_refuse_a_duplicated_number() {
    let (client, tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "Second"}))
        .await
        .unwrap();
    client
        .call_tool_text(
            "update_status",
            json!({"number": 1, "status": "superseded", "superseded_by": 2}),
        )
        .await
        .unwrap();
    let adr_dir = tmp.path().join("doc/adr");
    std::fs::copy(adr_dir.join("0002-second.md"), adr_dir.join("0002-copy.md")).unwrap();
    let snapshot = || {
        let mut files: Vec<_> = std::fs::read_dir(&adr_dir)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                (path.clone(), std::fs::read_to_string(path).unwrap())
            })
            .collect();
        files.sort();
        files
    };
    let before = snapshot();

    for (tool, args) in [
        ("update_status", json!({"number": 1, "status": "accepted"})),
        (
            "bulk_update_status",
            json!({"numbers": [1], "status": "accepted"}),
        ),
        (
            "link_adrs",
            json!({"source": 1, "target": 2, "link_type": "amends"}),
        ),
        ("create_adr", json!({"title": "Third", "supersedes": 2})),
    ] {
        let result = client.call_tool(tool, args).await.unwrap();
        assert!(
            result.all_text().contains("used by more than one file"),
            "{tool}: {}",
            result.all_text()
        );
    }
    assert_eq!(before, snapshot(), "a file changed");
}

#[tokio::test]
async fn test_status_change_tolerates_a_missing_superseding_adr() {
    for (tool, args) in [
        ("update_status", json!({"number": 1, "status": "accepted"})),
        (
            "bulk_update_status",
            json!({"numbers": [1], "status": "accepted"}),
        ),
    ] {
        let (client, tmp) = setup_client(false).await;
        client
            .call_tool_text("create_adr", json!({"title": "Second", "supersedes": 1}))
            .await
            .unwrap();
        let adr_dir = tmp.path().join("doc/adr");
        std::fs::rename(adr_dir.join("0002-second.md"), tmp.path().join("moved.md")).unwrap();

        let result = client.call_tool(tool, args).await.unwrap();
        let text = result.all_text();
        assert!(!result.is_error, "{tool}: {text}");
        if tool == "bulk_update_status" {
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(value["failed"], json!([]), "{text}");
        }
        let adr = Repository::open(tmp.path()).unwrap().get(1).unwrap();
        assert_eq!(adr.status, AdrStatus::Accepted, "{tool}");
    }
}

#[tokio::test]
async fn test_bulk_update_reports_a_missing_superseded_by_per_adr() {
    let (client, _tmp) = setup_client(false).await;
    let text = client
        .call_tool_text(
            "bulk_update_status",
            json!({"numbers": [1, 99], "status": "superseded", "superseded_by": 42}),
        )
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["failed"].as_array().unwrap().len(), 2, "{text}");
}

#[tokio::test]
async fn test_edits_count_an_unparseable_file_as_a_claim_on_the_number() {
    let (client, tmp) = setup_client(false).await;
    let adr_dir = tmp.path().join("doc/adr");
    std::fs::write(adr_dir.join("0001-copy.md"), [0xff, 0xfe]).unwrap();
    let result = client
        .call_tool(
            "update_status",
            json!({"number": 1, "status": "deprecated"}),
        )
        .await
        .unwrap();
    assert!(
        result.all_text().contains("used by more than one file"),
        "{}",
        result.all_text()
    );
}

#[tokio::test]
async fn test_update_content_title_renames_and_relinks() {
    let (client, tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "Use MySQL"}))
        .await
        .unwrap();
    client
        .call_tool_text("create_adr", json!({"title": "Use Redis"}))
        .await
        .unwrap();
    client
        .call_tool_text(
            "link_adrs",
            json!({"source": 3, "target": 2, "link_type": "relates-to"}),
        )
        .await
        .unwrap();

    let text = client
        .call_tool_text(
            "update_content",
            json!({"number": 2, "title": "Use PostgreSQL", "context": "We need SQL."}),
        )
        .await
        .unwrap();
    let response: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(response["title"], "Use PostgreSQL");
    assert!(
        response["path"]
            .as_str()
            .unwrap()
            .ends_with("0002-use-postgresql.md"),
        "{response}"
    );
    assert!(
        response["renamed_from"]
            .as_str()
            .unwrap()
            .ends_with("0002-use-mysql.md")
    );
    assert_eq!(response["updated_references"].as_array().unwrap().len(), 1);

    let repo = Repository::open(tmp.path()).unwrap();
    let adr = repo.get(2).unwrap();
    assert_eq!(adr.title, "Use PostgreSQL");
    assert!(adr.context.contains("We need SQL."));
    let other = std::fs::read_to_string(repo.get(3).unwrap().path.unwrap()).unwrap();
    assert!(other.contains("0002-use-postgresql.md"), "{other}");
}

#[tokio::test]
async fn test_update_content_title_alone_and_settled_warning() {
    let (client, _tmp) = setup_client(false).await;
    let text = client
        .call_tool_text(
            "update_content",
            json!({"number": 1, "title": "Record decisions"}),
        )
        .await
        .unwrap();
    let response: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(response["title"], "Record decisions");
    let warnings = response["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().unwrap().contains("title was changed")),
        "{response}"
    );
}

#[tokio::test]
async fn test_update_content_refused_body_leaves_title() {
    let (client, tmp) = setup_client(false).await;
    for args in [
        json!({"number": 1, "title": " "}),
        json!({"number": 1, "title": "New", "context": "## Not allowed"}),
    ] {
        let result = client
            .call_tool("update_content", args.clone())
            .await
            .unwrap();
        assert!(result.is_error, "{args}: {}", result.all_text());
    }
    let repo = Repository::open(tmp.path()).unwrap();
    assert_eq!(repo.get(1).unwrap().title, "Record architecture decisions");
}
