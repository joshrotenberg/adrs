//! `validate_adr`, `suggest_tags` and `run_doctor`.

use super::*;

#[tokio::test]
async fn test_validate_adr() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool_text("validate_adr", json!({"number": 1}))
        .await
        .unwrap();

    let validation: ValidationResult = serde_json::from_str(&result).unwrap();
    assert_eq!(validation.number, 1);
}

#[tokio::test]
async fn test_suggest_tags() {
    let (client, _tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use PostgreSQL for database",
                "context": "We need a relational database for storing user data and API records.",
                "decision": "Use PostgreSQL as the primary database."
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("suggest_tags", json!({"number": 2}))
        .await
        .unwrap();

    let suggestions: SuggestTagsResult = serde_json::from_str(&result).unwrap();
    assert_eq!(suggestions.number, 2);
    assert!(!suggestions.suggested_tags.is_empty());
}

#[tokio::test]
async fn test_suggest_tags_ignores_madr_placeholders_and_substrings() {
    // #486: MADR's Confirmation placeholder mentions "design" and "test",
    // and "sql" sits inside "PostgreSQL".
    let (client, _tmp) = setup_client(true).await;
    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Cache sessions in Redis",
                "format": "madr",
                "context": "Session lookups hit PostgreSQL on every request.",
                "decision": "Store sessions in Redis.",
                "consequences": "One more service to run."
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("suggest_tags", json!({"number": 2, "max_tags": 20}))
        .await
        .unwrap();
    let suggestions: SuggestTagsResult = serde_json::from_str(&result).unwrap();
    let tags: Vec<&str> = suggestions
        .suggested_tags
        .iter()
        .map(|t| t.tag.as_str())
        .collect();
    assert!(!tags.contains(&"testing"), "{result}");
    assert!(!tags.contains(&"architecture"), "{result}");
    let database = suggestions
        .suggested_tags
        .iter()
        .find(|t| t.tag == "database")
        .expect("redis still suggests database");
    assert!(!database.reason.contains("sql"), "{}", database.reason);
}

#[tokio::test]
async fn test_validate_adr_invalid_adr() {
    let (client, _tmp) = setup_client(false).await;

    client
        .call_tool_text("create_adr", json!({"title": "Incomplete ADR"}))
        .await
        .unwrap();

    // Blank the sections: " " trims to empty for validation but is truthy
    // to the template renderer (so it writes the space, not the placeholder).
    client
        .call_tool_text(
            "update_content",
            json!({"number": 2, "context": " ", "decision": " ", "consequences": " "}),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("validate_adr", json!({"number": 2}))
        .await
        .unwrap();

    let validation: ValidationResult = serde_json::from_str(&result).unwrap();
    assert_eq!(validation.number, 2);
    assert!(
        !validation.issues.is_empty(),
        "ADR with blank sections should have validation issues"
    );
}

#[tokio::test]
async fn test_run_doctor_reports_a_broken_link() {
    let (client, tmp) = setup_client(false).await;
    let path = tmp
        .path()
        .join("doc/adr/0001-record-architecture-decisions.md");
    let content = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        content.replace(
            "Accepted",
            "Accepted\n\nAmends [9. Missing](0009-missing.md)",
        ),
    )
    .unwrap();

    let text = client
        .call_tool_text("run_doctor", json!({}))
        .await
        .unwrap();
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(report["warning_count"].as_u64().unwrap() > 0, "{text}");
    let issues = report["issues"].as_array().unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i["message"].as_str().is_some_and(|m| m.contains('9'))),
        "{text}"
    );
}

#[tokio::test]
async fn test_run_doctor_filters_by_severity_and_pages() {
    let (client, temp) = setup_client(false).await;
    // A broken link (error) in an otherwise valid ADR.
    let repo = adrs_core::Repository::open(temp.path()).unwrap();
    let (_, path) = repo.new_adr("Second").unwrap();
    let content = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        content.replace("Proposed", "Proposed\n\nAmends [9. Gone](0009-gone.md)"),
    )
    .unwrap();

    let doctor = |args| {
        let client = &client;
        async move {
            let text = client.call_tool_text("run_doctor", args).await.unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap()
        }
    };
    let all = doctor(json!({})).await;
    let total = all["issues"].as_array().unwrap().len();
    assert!(total >= 1, "{all}");

    let errors = doctor(json!({"severity": "error"})).await;
    let error_issues = errors["issues"].as_array().unwrap();
    assert_eq!(
        error_issues.len() as u64,
        all["error_count"].as_u64().unwrap()
    );
    assert!(error_issues.iter().all(|i| i["severity"] == "error"));
    // Counts still cover every issue.
    assert_eq!(errors["warning_count"], all["warning_count"]);

    let one = doctor(json!({"limit": 1})).await;
    assert_eq!(one["issues"].as_array().unwrap().len(), 1);
    assert_eq!(one["issues"][0], all["issues"][0]);

    let tools = client.list_all_tools().await.unwrap();
    let schema = serde_json::to_value(
        &tools
            .iter()
            .find(|t| t.name == "run_doctor")
            .unwrap()
            .input_schema,
    )
    .unwrap();
    assert_eq!(schema["type"], "object", "{schema}");
    assert!(schema["properties"]["severity"].is_object(), "{schema}");

    let bad = client
        .call_tool("run_doctor", json!({"severity": "fatal"}))
        .await
        .unwrap();
    assert!(bad.is_error);
}

#[tokio::test]
async fn test_run_doctor_healthy_repo() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool_text("run_doctor", json!({}))
        .await
        .unwrap();

    let report: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert!(report["healthy"].is_boolean());
    assert!(report["issues"].is_array());
    assert!(
        report["config_warnings"].as_array().unwrap().is_empty(),
        "fresh repo should have no config warnings"
    );
    assert_eq!(
        report["error_count"].as_u64().unwrap(),
        0,
        "fresh repo should have no errors"
    );
}

#[tokio::test]
async fn test_list_and_doctor_toml_file_combinations() {
    use adrs_core::{CONFIG_FILE, HIDDEN_CONFIG_FILE, LEGACY_CONFIG_FILE, Repository};

    for ng in [false, true] {
        for (toml, hidden, legacy) in [
            (false, false, false),
            (false, false, true),
            (false, true, false),
            (false, true, true),
            (true, false, false),
            (true, false, true),
            (true, true, false),
            (true, true, true),
        ] {
            let expect_dup = toml && hidden;
            let temp = tempfile::tempdir().unwrap();
            Repository::init(temp.path(), None, ng).unwrap();
            let _ = std::fs::remove_file(temp.path().join(CONFIG_FILE));
            let _ = std::fs::remove_file(temp.path().join(HIDDEN_CONFIG_FILE));
            let _ = std::fs::remove_file(temp.path().join(LEGACY_CONFIG_FILE));
            if toml {
                std::fs::write(temp.path().join(CONFIG_FILE), "adr_dir = \"doc/adr\"\n").unwrap();
            }
            if hidden {
                std::fs::write(
                    temp.path().join(HIDDEN_CONFIG_FILE),
                    "adr_dir = \"doc/adr\"\n",
                )
                .unwrap();
            }
            if legacy {
                std::fs::write(temp.path().join(LEGACY_CONFIG_FILE), "doc/adr\n").unwrap();
            }

            let router = build_router(temp.path().to_path_buf());
            let transport = ChannelTransport::new(router);
            let client = McpClient::connect(transport).await.unwrap();
            client.initialize("test-client", "1.0.0").await.unwrap();

            let listed = client.call_tool_text("list_adrs", json!({})).await.unwrap();
            assert!(
                listed.contains("number") || listed.contains("["),
                "list_adrs should succeed for toml={toml} hidden={hidden} legacy={legacy} ng={ng}, got {listed}"
            );

            let result = client
                .call_tool_text("run_doctor", json!({}))
                .await
                .unwrap();
            let report: serde_json::Value = serde_json::from_str(&result).unwrap();
            assert!(
                report["issues"].is_array(),
                "run_doctor should return issues for toml={toml} hidden={hidden} legacy={legacy} ng={ng}"
            );
            let warnings = report["config_warnings"].as_array().unwrap();
            let has_dup = warnings.iter().any(|w| {
                w.as_str().is_some_and(|s| {
                    s.contains("both adrs.toml and .adrs.toml are present; using adrs.toml")
                })
            });
            assert_eq!(
                has_dup, expect_dup,
                "run_doctor config_warnings dual-TOML mismatch for toml={toml} hidden={hidden} legacy={legacy} ng={ng}: {warnings:?}"
            );
        }
    }
}

#[tokio::test]
async fn test_validate_adr_reports_lint_issues_like_run_doctor() {
    let (client, _tmp) = setup_client(true).await;
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Pick a database", "format": "madr", "decision": "Use Postgres."}),
        )
        .await
        .unwrap();

    let text = client
        .call_tool_text("validate_adr", json!({"number": 2}))
        .await
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(&text).unwrap();
    let rule_ids = |issues: &serde_json::Value, path: Option<&str>| -> Vec<String> {
        let mut ids: Vec<String> = issues
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| path.is_none_or(|p| i["path"] == p))
            .map(|i| i["rule_id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    };
    let validated = rule_ids(&result["issues"], None);
    assert!(validated.iter().any(|id| id.starts_with("ADR")), "{text}");

    // The same issues run_doctor reports for that file (#442).
    let doctor: serde_json::Value = serde_json::from_str(
        &client
            .call_tool_text("run_doctor", json!({"limit": 1000}))
            .await
            .unwrap(),
    )
    .unwrap();
    let path = result["issues"][0]["path"].as_str().unwrap();
    assert_eq!(rule_ids(&doctor["issues"], Some(path)), validated);
}

#[tokio::test]
async fn test_validate_adr_honors_doctor_ignore() {
    let (client, tmp) = setup_client(false).await;
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Pick a database", "context": "C.", "decision": "D.",
                       "consequences": "E."}),
        )
        .await
        .unwrap();
    let path = tmp.path().join("doc/adr/0002-pick-a-database.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let without_date: String = content
        .lines()
        .filter(|line| !line.starts_with("Date:"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(&path, without_date).unwrap();

    let text = client
        .call_tool_text("validate_adr", json!({"number": 2}))
        .await
        .unwrap();
    assert!(text.contains("ADR003"), "{text}");

    std::fs::write(
        tmp.path().join(".adrs.toml"),
        "[doctor]\nignore = [\"ADR003\"]\n",
    )
    .unwrap();
    let text = client
        .call_tool_text("validate_adr", json!({"number": 2}))
        .await
        .unwrap();
    assert!(!text.contains("ADR003"), "{text}");
}
