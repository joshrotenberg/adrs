//! `create_adr`, including MADR sections and custom templates.

use super::*;

// A localized template exercises content that built-in templates cannot produce.
const FRENCH_TEMPLATE: &str = r#"{% if is_ng %}---
number: {{ number }}
title: {{ title | tojson }}
status: {{ status | lower }}
date: {{ date }}
---
{% endif %}# {{ number }}. {{ title }}

## Contexte

{{ context or "Pourquoi cette décision ?" }}

## Décision

{{ decision or "À compléter." }}

## Conséquences

{{ consequences or "À évaluer." }}
"#;

#[tokio::test]
async fn test_create_adr_and_get() {
    let (client, _tmp) = setup_client(false).await;

    // Create a new ADR
    let result = client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use PostgreSQL",
                "context": "We need a database.",
                "decision": "Use PostgreSQL.",
                "consequences": "Need DBA skills."
            }),
        )
        .await
        .unwrap();

    let created: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(created["number"], 2);
    assert_eq!(created["status"], "proposed");

    // Retrieve it back
    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();

    let adr: AdrDetail = serde_json::from_str(&result).unwrap();
    assert_eq!(adr.title, "Use PostgreSQL");
}

#[tokio::test]
async fn test_create_madr_fills_every_section() {
    // #490: a MADR ADR can be created with no placeholder text left.
    let (client, tmp) = setup_client(true).await;
    let result = client
            .call_tool_text(
                "create_adr",
                json!({
                    "title": "Cache sessions in Redis",
                    "format": "madr",
                    "context": "Session lookups are slow.",
                    "decision": "Chosen option: \"Redis\", because it is fast and persists.",
                    "consequences": "* Good, because lookups are fast.\n* Bad, because one more service.",
                    "decision_drivers": ["Latency", "Operational cost"],
                    "considered_options": [
                        {"title": "Redis", "pros": ["it persists"], "cons": ["Bad, because it needs memory"]},
                        {"title": "Memcached", "description": "Plain cache.", "neutral": ["it is familiar"]}
                    ],
                    "confirmation": "A load test in CI checks p99 latency.",
                    "more_information": "Revisit after a year."
                }),
            )
            .await
            .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["warnings"], json!([]), "{result}");

    let content = madr_file(&tmp, 2);
    assert!(!content.contains('{'), "placeholder left:\n{content}");
    for text in [
        "## Decision Drivers\n\n* Latency\n* Operational cost",
        "## Considered Options\n\n* Redis\n* Memcached",
        "### Confirmation\n\nA load test in CI checks p99 latency.",
        "### Redis\n\n* Good, because it persists\n* Bad, because it needs memory",
        "### Memcached\n\nPlain cache.\n\n* Neutral, because it is familiar",
        "## More Information\n\nRevisit after a year.",
    ] {
        assert!(content.contains(text), "missing {text:?}:\n{content}");
    }
}

#[tokio::test]
async fn test_create_madr_sections_need_madr_format_and_variant() {
    let (client, tmp) = setup_client(true).await;
    let result = client
        .call_tool(
            "create_adr",
            json!({"title": "Nygard", "decision_drivers": ["Speed"]}),
        )
        .await
        .unwrap();
    assert!(result.is_error, "{}", result.all_text());
    assert!(result.all_text().contains("madr"), "{}", result.all_text());

    let result = client
            .call_tool(
                "create_adr",
                json!({"title": "Minimal", "format": "madr", "variant": "minimal", "confirmation": "Review"}),
            )
            .await
            .unwrap();
    assert!(result.is_error, "{}", result.all_text());
    assert!(
        result.all_text().contains("minimal"),
        "{}",
        result.all_text()
    );

    // Refused calls create nothing.
    let list = client.call_tool_text("list_adrs", json!({})).await.unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&list).unwrap().adrs;
    assert_eq!(adrs.len(), 1, "{list}");

    // Option titles alone fit the minimal variant.
    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Minimal",
                "format": "madr",
                "variant": "minimal",
                "considered_options": [{"title": "A"}, {"title": "B"}]
            }),
        )
        .await
        .unwrap();
    assert!(madr_file(&tmp, 2).contains("## Considered Options\n\n* A\n* B"));
}

#[tokio::test]
async fn test_create_adr_madr_with_consequences() {
    let (client, _tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use Redis for caching",
                "format": "madr",
                "context": "We need caching.",
                "decision": "Chosen option: \"Redis\", because it is fast.",
                "consequences": "* Good, because it provides pub/sub"
            }),
        )
        .await
        .unwrap();

    let result = client
        .call_tool_text("get_adr", json!({"number": 2}))
        .await
        .unwrap();
    let adr: AdrDetail = serde_json::from_str(&result).unwrap();

    assert!(adr.content.contains("### Consequences"));
    assert!(adr.content.contains("* Good, because it provides pub/sub"));
}

#[tokio::test]
async fn test_create_adr_explicit_custom_template() {
    for ng in [false, true] {
        for absolute in [false, true] {
            let (client, temp) = setup_client(ng).await;
            let path = temp.path().join("français.md");
            std::fs::write(&path, FRENCH_TEMPLATE).unwrap();
            let config_path = temp
                .path()
                .join(if ng { "adrs.toml" } else { ".adrs.toml" });
            std::fs::write(
                config_path,
                format!(
                    "mode = \"{}\"\n[templates]\ncustom = \"missing.md\"\n",
                    if ng { "nextgen" } else { "compatible" }
                ),
            )
            .unwrap();

            let result = client
                .call_tool_text(
                    "create_adr",
                    json!({
                        "title": "Utiliser PostgreSQL",
                        "template": if absolute { path } else { PathBuf::from("français.md") },
                        "format": "madr",
                        "variant": "bare"
                    }),
                )
                .await
                .unwrap();
            let created: serde_json::Value = serde_json::from_str(&result).unwrap();
            let content =
                std::fs::read_to_string(temp.path().join(created["path"].as_str().unwrap()))
                    .unwrap();
            assert!(content.contains("# 2. Utiliser PostgreSQL"));
            assert!(content.contains("## Décision\n\nÀ compléter."));
            assert!(!content.contains("## Decision Outcome"));
            assert_eq!(content.starts_with("---\n"), ng);
        }
    }
}

#[tokio::test]
async fn test_create_adr_configured_custom_template() {
    for ng in [false, true] {
        let (client, temp) = setup_client(ng).await;
        std::fs::create_dir(temp.path().join("templates")).unwrap();
        std::fs::write(temp.path().join("templates/fr.md"), FRENCH_TEMPLATE).unwrap();
        let config_path = temp
            .path()
            .join(if ng { "adrs.toml" } else { ".adrs.toml" });
        std::fs::write(
            config_path,
            format!(
                "mode = \"{}\"\n[templates]\ncustom = \"templates/fr.md\"\n",
                if ng { "nextgen" } else { "compatible" }
            ),
        )
        .unwrap();

        // Superseding must select the same template as ordinary creation.
        for supersedes in [None, Some(1)] {
            let result = client
                .call_tool_text(
                    "create_adr",
                    json!({"title": "Décision française", "supersedes": supersedes}),
                )
                .await
                .unwrap();
            let created: serde_json::Value = serde_json::from_str(&result).unwrap();
            let content =
                std::fs::read_to_string(temp.path().join(created["path"].as_str().unwrap()))
                    .unwrap();
            assert!(content.contains("## Contexte"));
            assert!(content.contains("## Conséquences"));
            assert_eq!(content.starts_with("---\n"), ng);
        }
    }
}

#[tokio::test]
async fn test_create_adr_localized_content_before_rendering() {
    for ng in [false, true] {
        for configured in [false, true] {
            for supersedes in [None, Some(1)] {
                let (client, temp) = setup_client(ng).await;
                let template = format!(
                    "{}\nParticipants: {{{{ decision_makers | join(', ') }}}}; {{{{ consulted | join(', ') }}}}; {{{{ informed | join(', ') }}}}\nTags: {{{{ tags | join(', ') }}}}\n{{% for link in links %}}{{{{ link.kind }}}}: {{{{ link.target }}}}{{% endfor %}}\n",
                    FRENCH_TEMPLATE
                );
                std::fs::write(temp.path().join("fr.md"), template).unwrap();
                std::fs::write(
                    temp.path()
                        .join(if ng { "adrs.toml" } else { ".adrs.toml" }),
                    format!(
                        "mode = \"{}\"\ndefault_status = \"accepted\"\n[templates]\n{}",
                        if ng { "nextgen" } else { "compatible" },
                        if configured {
                            "custom = \"fr.md\"\n"
                        } else {
                            ""
                        }
                    ),
                )
                .unwrap();
                let mut args = json!({
                    "title": "Avec contenu",
                    "template": if configured { None } else { Some("fr.md") },
                    "supersedes": supersedes,
                    "context": "Parce que.",
                    "decision": "Utiliser PostgreSQL.",
                    "consequences": "Former l'équipe."
                });
                // Tags and people need NextGen mode, custom template or not.
                if ng {
                    args["decision_makers"] = json!(["Alice"]);
                    args["consulted"] = json!(["Bob"]);
                    args["informed"] = json!(["Carol"]);
                    args["tags"] = json!(["database"]);
                }
                let result = client.call_tool_text("create_adr", args).await.unwrap();
                let created: serde_json::Value = serde_json::from_str(&result).unwrap();
                let content =
                    std::fs::read_to_string(temp.path().join(created["path"].as_str().unwrap()))
                        .unwrap();
                assert!(content.contains("## Contexte\n\nParce que."));
                assert!(content.contains("## Décision\n\nUtiliser PostgreSQL."));
                assert!(content.contains("## Conséquences\n\nFormer l'équipe."));
                assert_eq!(content.contains("Participants: Alice; Bob; Carol"), ng);
                assert_eq!(content.contains("Tags: database"), ng);
                assert_eq!(content.contains("Supersedes: 1"), supersedes.is_some());
                assert_eq!(created["status"], "accepted");
                assert_eq!(created["content_populated"], true);
                let repo = Repository::open(temp.path()).unwrap();
                assert_eq!(repo.list().unwrap().len(), 2);
                assert_eq!(
                    repo.get(1).unwrap().status == AdrStatus::Superseded,
                    supersedes.is_some()
                );
                if supersedes.is_some() {
                    assert!(
                        repo.get(1)
                            .unwrap()
                            .links
                            .iter()
                            .any(|link| link.target == 2 && link.kind == LinkKind::SupersededBy)
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn test_create_adr_rejects_templates_outside_repository() {
    let (client, temp) = setup_client(false).await;
    let outside = tempfile::tempdir_in(temp.path().parent().unwrap()).unwrap();
    let outside_path = outside.path().join("outside.md");
    std::fs::write(&outside_path, FRENCH_TEMPLATE).unwrap();
    let paths = vec![
        outside_path,
        PathBuf::from("..")
            .join(outside.path().file_name().unwrap())
            .join("outside.md"),
    ];
    #[cfg(unix)]
    let paths = {
        let mut paths = paths;
        std::os::unix::fs::symlink(outside.path(), temp.path().join("escape")).unwrap();
        paths.push(PathBuf::from("escape/outside.md"));
        paths
    };
    for path in paths {
        let result = client
            .call_tool(
                "create_adr",
                json!({
                    "title": "Must not be created", "template": path, "supersedes": 1
                }),
            )
            .await
            .unwrap();
        assert!(result.is_error);
        assert!(result.all_text().contains("within the repository root"));
    }
    let repo = Repository::open(temp.path()).unwrap();
    assert_eq!(repo.list().unwrap().len(), 1);
    assert_ne!(repo.get(1).unwrap().status, AdrStatus::Superseded);

    // Configuration is operator-controlled and may still reference external files.
    std::fs::write(
        temp.path().join(".adrs.toml"),
        format!(
            "[templates]\ncustom = {}\n",
            serde_json::to_string(outside.path().join("outside.md").to_str().unwrap()).unwrap()
        ),
    )
    .unwrap();
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Trusted config", "context": "Contenu."}),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn test_create_adr_invalid_template_config() {
    for field in ["format", "variant"] {
        let (client, temp) = setup_client(false).await;
        std::fs::write(
            temp.path().join(".adrs.toml"),
            format!("[templates]\n{field} = \"invalid\"\n"),
        )
        .unwrap();
        let result = client
            .call_tool("create_adr", json!({"title": "Invalid config"}))
            .await
            .unwrap();
        assert!(result.is_error);
        let text = result.all_text();
        assert!(
            text.contains(&format!("unknown template {field} 'invalid'")),
            "{text}"
        );
    }
}

#[tokio::test]
async fn test_create_adr_custom_template_missing_superseded_does_not_write() {
    let (client, temp) = setup_client(false).await;
    std::fs::write(temp.path().join("fr.md"), FRENCH_TEMPLATE).unwrap();
    let initial_path = temp
        .path()
        .join("doc/adr/0001-record-architecture-decisions.md");
    let original = std::fs::read(&initial_path).unwrap();
    let result = client
        .call_tool(
            "create_adr",
            json!({
                "title": "Invalid supersedes", "template": "fr.md", "supersedes": 999,
                "context": "Parce que."
            }),
        )
        .await
        .unwrap();
    assert!(result.is_error);
    assert_eq!(
        std::fs::read_dir(temp.path().join("doc/adr"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(std::fs::read(initial_path).unwrap(), original);
}

#[tokio::test]
async fn test_create_adr_builtin_overrides_configured_custom_template() {
    let (client, temp) = setup_client(true).await;
    std::fs::write(
        temp.path().join("adrs.toml"),
        "[templates]\nformat = \"madr\"\nvariant = \"bare-minimal\"\ncustom = \"missing.md\"\n",
    )
    .unwrap();
    for params in [
        json!({"title": "Format override", "format": "nygard"}),
        json!({"title": "Variant override", "variant": "minimal"}),
    ] {
        let nygard = params.get("format").is_some();
        let result = client.call_tool_text("create_adr", params).await.unwrap();
        let created: serde_json::Value = serde_json::from_str(&result).unwrap();
        let content =
            std::fs::read_to_string(temp.path().join(created["path"].as_str().unwrap())).unwrap();
        if nygard {
            assert!(content.contains("## Context\n\n\n"));
            assert!(!content.contains("What is the issue"));
        } else {
            assert!(content.contains("## Context and Problem Statement"));
            assert!(!content.contains("## Decision Drivers"));
        }
    }
}

#[tokio::test]
async fn test_create_adr_custom_template_errors_do_not_write() {
    for configured in [false, true] {
        for broken_template in [None, Some("{% if %}"), Some("{{ missing_function() }}")] {
            let (client, temp) = setup_client(false).await;
            if let Some(content) = broken_template {
                std::fs::write(temp.path().join("broken.md"), content).unwrap();
            }
            let mut params = json!({"title": "Must not be created", "supersedes": 1});
            if configured {
                std::fs::write(
                    temp.path().join(".adrs.toml"),
                    "[templates]\ncustom = \"broken.md\"\n",
                )
                .unwrap();
            } else {
                params["template"] = json!("broken.md");
            }
            let initial_path = temp
                .path()
                .join("doc/adr/0001-record-architecture-decisions.md");
            let original = std::fs::read(&initial_path).unwrap();
            let result = client.call_tool("create_adr", params).await.unwrap();
            assert!(result.is_error, "{}", result.all_text());
            if broken_template.is_none() {
                assert!(result.all_text().contains("broken.md"));
            }
            assert_eq!(
                std::fs::read_dir(temp.path().join("doc/adr"))
                    .unwrap()
                    .count(),
                1
            );
            assert_eq!(std::fs::read(initial_path).unwrap(), original);
        }
    }
}

#[tokio::test]
async fn test_create_adr_madr_format() {
    let (client, _tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use MADR format",
                "format": "madr"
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
        adr.content.contains("Context and Problem Statement"),
        "MADR format ADR should contain 'Context and Problem Statement', got:\n{}",
        adr.content
    );
}

#[tokio::test]
async fn test_create_adr_madr_with_decision_makers() {
    let (client, _tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use MADR with decision makers",
                "format": "madr",
                "decision_makers": ["Alice", "Bob"]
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
        adr.content.contains("Alice"),
        "MADR ADR content should contain 'Alice', got:\n{}",
        adr.content
    );
    assert!(
        adr.content.contains("Bob"),
        "MADR ADR content should contain 'Bob', got:\n{}",
        adr.content
    );
}

#[tokio::test]
async fn test_create_adr_with_tags_ng_mode() {
    let (client, _tmp) = setup_client(true).await;

    client
        .call_tool_text(
            "create_adr",
            json!({
                "title": "Use Redis for caching",
                "tags": ["api", "security"]
            }),
        )
        .await
        .unwrap();

    // Verify tag filter works for the newly created ADR
    let result = client
        .call_tool_text("list_adrs", json!({"tag": "api"}))
        .await
        .unwrap();
    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(&result).unwrap().adrs;
    assert!(
        adrs.iter().any(|a| a.number == 2),
        "ADR #2 should appear when filtering by tag 'api'"
    );
}

#[tokio::test]
async fn test_create_adr_with_tags_or_people_in_compatible_mode_is_refused() {
    // Same rule as `adrs new` (#442): refused before anything is written.
    let (client, temp) = setup_client(false).await;

    for extra in [json!({"tags": ["api"]}), json!({"consulted": ["Bob"]})] {
        let mut args = json!({"title": "ADR with tags in compat mode"});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let result = client.call_tool("create_adr", args).await.unwrap();
        assert!(result.is_error, "{extra}");
        assert!(
            result.all_text().contains("NextGen mode"),
            "{}",
            result.all_text()
        );
    }
    let repo = Repository::open(temp.path()).unwrap();
    assert_eq!(repo.list().unwrap().len(), 1);
}

#[tokio::test]
async fn test_create_adr_madr_variant_bare() {
    // The MADR bare template uses empty YAML fields (decision-makers:, consulted:,
    // informed: with no values), which the current parser cannot round-trip. This
    // test therefore only verifies that create_adr accepts format=madr + variant=bare
    // and succeeds (produces a file at the returned path). A full read-back test is
    // not feasible here until the parser handles null YAML values.
    let (client, _tmp) = setup_client(true).await;

    let result = client
        .call_tool(
            "create_adr",
            json!({
                "title": "MADR bare variant ADR",
                "format": "madr",
                "variant": "bare"
            }),
        )
        .await
        .unwrap();

    assert!(
        !result.is_error,
        "create_adr with format=madr and variant=bare should succeed"
    );

    let text = result.all_text();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["number"], 2, "created ADR should be number 2");
    assert_eq!(
        value["status"], "proposed",
        "created ADR should be Proposed"
    );
}

#[tokio::test]
async fn test_create_adr_invalid_format() {
    let (client, _tmp) = setup_client(false).await;

    let result = client
        .call_tool(
            "create_adr",
            json!({
                "title": "Invalid format test",
                "format": "bogus"
            }),
        )
        .await
        .unwrap();

    assert!(
        result.is_error,
        "create_adr with invalid format should return an error"
    );
}

#[tokio::test]
async fn test_create_adr_invalid_variant() {
    let (client, _tmp) = setup_client(false).await;

    let result = client
        .call_tool(
            "create_adr",
            json!({
                "title": "Invalid variant test",
                "variant": "bogus"
            }),
        )
        .await
        .unwrap();

    assert!(
        result.is_error,
        "create_adr with invalid variant should return an error"
    );
}

#[tokio::test]
async fn test_create_adr_bad_supersedes_writes_nothing() {
    for ng in [false, true] {
        let (client, tmp) = setup_client(ng).await;
        let result = client
            .call_tool("create_adr", json!({"title": "Orphan", "supersedes": 99}))
            .await
            .unwrap();
        assert!(result.is_error);
        let count = std::fs::read_dir(tmp.path().join("doc/adr"))
            .unwrap()
            .count();
        assert_eq!(count, 1, "failed create must not leave a file behind");
    }
}

#[tokio::test]
async fn test_section_text_with_heading_is_refused() {
    let (client, tmp) = setup_client(false).await;
    client
        .call_tool_text("create_adr", json!({"title": "A"}))
        .await
        .unwrap();
    let path = tmp.path().join("doc/adr/0002-a.md");
    let before = std::fs::read_to_string(&path).unwrap();

    let result = client
        .call_tool(
            "update_content",
            json!({"number": 2, "decision": "We do it.\n\n## Status\n\nAccepted"}),
        )
        .await
        .unwrap();
    assert!(result.is_error);
    assert!(
        result.all_text().contains("heading"),
        "{}",
        result.all_text()
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);

    // Headings inside a code fence and level-3 headings are fine.
    let result = client
        .call_tool(
            "update_content",
            json!({"number": 2, "decision": "### Detail\n\n```md\n## Status\n```"}),
        )
        .await
        .unwrap();
    assert!(!result.is_error, "{}", result.all_text());

    let result = client
        .call_tool(
            "create_adr",
            json!({"title": "B", "context": "# Top\n\ntext"}),
        )
        .await
        .unwrap();
    assert!(result.is_error);
    assert!(!tmp.path().join("doc/adr/0003-b.md").exists());
}

#[tokio::test]
async fn test_create_adr_refuses_empty_or_multiline_title() {
    let (client, tmp) = setup_client(false).await;
    for title in ["", "   ", "Line one\nLine two"] {
        let result = client
            .call_tool("create_adr", json!({"title": title}))
            .await
            .unwrap();
        assert!(result.is_error, "title {title:?} must be refused");
    }
    assert_eq!(
        std::fs::read_dir(tmp.path().join("doc/adr"))
            .unwrap()
            .count(),
        1
    );
}

#[tokio::test]
async fn test_madr_sections_are_not_glued_together() {
    let (client, _tmp) = setup_client(true).await;
    client
        .call_tool_text(
            "create_adr",
            json!({"title": "Pick a database", "format": "madr",
                       "context": "We need storage.", "decision": "Use Postgres.",
                       "consequences": "Ops work."}),
        )
        .await
        .unwrap();

    let text = client
        .call_tool_text("get_adr", json!({"number": 2, "sections": true}))
        .await
        .unwrap();
    let detail: serde_json::Value = serde_json::from_str(&text).unwrap();
    let decision = detail["sections"]["decision"].as_str().unwrap();
    assert!(
        decision.starts_with("Use Postgres.\n\n### Confirmation"),
        "{decision}"
    );
}

#[tokio::test]
async fn test_create_madr_reports_placeholder_sections() {
    let (client, _tmp) = setup_client(true).await;
    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Pick a database", "format": "madr",
                       "context": "We need storage.", "decision": "Use Postgres."}),
        )
        .await
        .unwrap();
    let response: serde_json::Value = serde_json::from_str(&text).unwrap();
    let warnings = response["warnings"].to_string();
    assert!(warnings.contains("Considered Options"), "{warnings}");
    assert!(warnings.contains("Confirmation"), "{warnings}");
    assert!(
        !warnings.contains("Context and Problem Statement"),
        "{warnings}"
    );
}

#[tokio::test]
async fn test_create_with_custom_template_reports_dropped_fields() {
    let (client, tmp) = setup_client(false).await;
    std::fs::write(
            tmp.path().join("short.md"),
            "# {{ number }}. {{ title }}\n\nDate: {{ date }}\n\n## Status\n\n{{ status }}\n\n## Context\n\n{{ context }}\n\n## Decision\n\n{{ decision }}\n",
        )
        .unwrap();
    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Short", "template": "short.md",
                       "context": "Some context.", "decision": "A decision.",
                       "consequences": "Never written."}),
        )
        .await
        .unwrap();
    let response: serde_json::Value = serde_json::from_str(&text).unwrap();
    let warnings = response["warnings"].to_string();
    assert!(
        warnings.contains("'consequences' was not written"),
        "{warnings}"
    );
    assert!(!warnings.contains("'context'"), "{warnings}");
}

#[tokio::test]
async fn test_create_dropped_field_check_matches_whole_lines() {
    let (client, tmp) = setup_client(false).await;
    std::fs::write(
        tmp.path().join("ctx.md"),
        "# {{ number }}. {{ title }}\n\n## Status\n\n{{ status }}\n\n## Context\n\n{{ context }}\n",
    )
    .unwrap();
    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Caching", "template": "ctx.md",
                       "context": "Use Redis for cache.", "decision": "Use Redis"}),
        )
        .await
        .unwrap();
    let warnings =
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
    assert!(
        warnings.contains("'decision' was not written"),
        "{warnings}"
    );

    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Rationale", "format": "madr",
                       "decision": "### Rationale\nFast."}),
        )
        .await
        .unwrap();
    let warnings =
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
    assert!(!warnings.contains("was not written"), "{warnings}");

    std::fs::write(
        tmp.path().join("inline.md"),
        "# {{ number }}. {{ title }}\n\n## Status\n\n{{ status }}\n\nDecision: {{ decision }}\n",
    )
    .unwrap();
    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Inline", "template": "inline.md", "decision": "Use Redis."}),
        )
        .await
        .unwrap();
    let warnings =
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
    assert!(!warnings.contains("was not written"), "{warnings}");

    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Same text", "template": "ctx.md",
                       "context": "Use Redis.", "decision": "Use Redis."}),
        )
        .await
        .unwrap();
    let warnings =
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
    assert!(
        warnings.contains("'decision' was not written"),
        "{warnings}"
    );
}

#[tokio::test]
async fn test_create_accepts_fields_rendered_on_one_line() {
    let (client, tmp) = setup_client(false).await;
    std::fs::write(
        tmp.path().join("pair.md"),
        "# {{ number }}. {{ title }}\n\n{{ status }}\n\n{{ context }} -> {{ decision }}\n",
    )
    .unwrap();
    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Pair", "template": "pair.md",
                       "context": "Latency", "decision": "Cache"}),
        )
        .await
        .unwrap();
    let warnings =
        serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
    assert!(!warnings.contains("was not written"), "{warnings}");
}

#[tokio::test]
async fn test_create_dropped_field_check_follows_conditionals_and_filters() {
    let (client, tmp) = setup_client(false).await;
    std::fs::write(
            tmp.path().join("cond.md"),
            "# {{ number }}. {{ title }}\n\n{{ status }}\n\n## Decision\n\n{% if context %}{{ decision }}{% endif %}\n",
        )
        .unwrap();
    std::fs::write(
        tmp.path().join("upper.md"),
        "# {{ number }}. {{ title }}\n\n{{ status }}\n\n## Decision\n\n{{ decision | upper }}\n",
    )
    .unwrap();
    for (template, dropped) in [("cond.md", true), ("upper.md", false)] {
        let text = client
            .call_tool_text(
                "create_adr",
                json!({"title": template, "template": template, "decision": "Cache"}),
            )
            .await
            .unwrap();
        let warnings =
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["warnings"].to_string();
        assert_eq!(
            warnings.contains("'decision' was not written"),
            dropped,
            "{template}: {warnings}"
        );
    }
}

#[tokio::test]
async fn test_create_reports_field_dropped_even_when_title_matches() {
    let (client, tmp) = setup_client(false).await;
    std::fs::write(
        tmp.path().join("bare.md"),
        "# {{ number }}. {{ title }}\n\n## Status\n\n{{ status }}\n",
    )
    .unwrap();
    let text = client
        .call_tool_text(
            "create_adr",
            json!({"title": "Cache", "template": "bare.md",
                       "decision": "Cache\nUse Redis."}),
        )
        .await
        .unwrap();
    let response: serde_json::Value = serde_json::from_str(&text).unwrap();
    let warnings = response["warnings"].to_string();
    assert!(
        warnings.contains("'decision' was not written"),
        "{warnings}"
    );
}
