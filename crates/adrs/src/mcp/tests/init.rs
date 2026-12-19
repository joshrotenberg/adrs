//! `init_repository` and the uninitialized server.

use super::*;

/// Helper: create an MCP client bound to an existing but *uninitialized*
/// directory (no `Repository::init` call), mirroring `mcp serve` started at
/// an unconfigured path.
async fn setup_uninitialized_client() -> (McpClient, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let router = build_router(temp.path().to_path_buf());
    let transport = ChannelTransport::new(router);
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    (client, temp)
}

async fn client_for_root(root: PathBuf) -> McpClient {
    let transport = ChannelTransport::new(build_router(root));
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    client
}

#[tokio::test]
async fn test_init_repository_refuses_a_missing_or_file_root() {
    let temp = tempfile::tempdir().unwrap();
    let client = client_for_root(temp.path().join("missing")).await;
    let result = client
        .call_tool("init_repository", json!({}))
        .await
        .unwrap();
    assert!(result.is_error, "{}", result.all_text());
    assert!(
        result.all_text().contains("Repository root does not exist"),
        "{}",
        result.all_text()
    );

    let file = temp.path().join("file");
    std::fs::write(&file, "").unwrap();
    let client = client_for_root(file).await;
    let result = client
        .call_tool("init_repository", json!({}))
        .await
        .unwrap();
    assert!(result.is_error, "{}", result.all_text());
    assert!(
        result.all_text().contains("not a directory"),
        "{}",
        result.all_text()
    );
}

#[tokio::test]
async fn test_uninitialized_server_advertises_init_tool() {
    let (client, _tmp) = setup_uninitialized_client().await;
    let tools = client.list_all_tools().await.unwrap();
    assert_eq!(tools.len(), 17, "expected 17 tools, got {}", tools.len());
    let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
    assert!(
        names.contains(&"init_repository"),
        "init_repository must be available before initialization"
    );
}

#[tokio::test]
async fn test_repository_tools_error_before_init_without_terminating() {
    let (client, _tmp) = setup_uninitialized_client().await;

    // A repository-dependent tool returns a structured error, not a crash.
    let result = client.call_tool("list_adrs", json!({})).await.unwrap();
    assert!(
        result.is_error,
        "list_adrs should error before initialization"
    );

    // The server is still alive and responsive after the failed call.
    client.ping().await.unwrap();

    // And it can still be initialized in the same session.
    let init = client
        .call_tool("init_repository", json!({}))
        .await
        .unwrap();
    assert!(
        !init.is_error,
        "init_repository should succeed on empty dir"
    );
}

#[tokio::test]
async fn test_init_repository_compatible_mode() {
    let (client, temp) = setup_uninitialized_client().await;

    let result = client
        .call_tool_text("init_repository", json!({}))
        .await
        .unwrap();
    let init: serde_json::Value = serde_json::from_str(&result).unwrap();

    assert_eq!(init["mode"], "compatible");
    assert_eq!(init["adr_directory"], "doc/adr");
    assert!(
        init["config_path"].as_str().unwrap().ends_with(".adr-dir"),
        "compatible mode writes .adr-dir, got {}",
        init["config_path"]
    );
    assert!(temp.path().join(".adr-dir").exists());

    // The initial ADR exists and repository tools now work in the same session.
    let initial = init["initial_adr_path"].as_str().unwrap();
    assert!(
        temp.path().join(initial).exists(),
        "initial ADR path should exist: {initial}"
    );

    let adrs: Vec<AdrSummary> = serde_json::from_str::<AdrList>(
        &client.call_tool_text("list_adrs", json!({})).await.unwrap(),
    )
    .unwrap()
    .adrs;
    assert_eq!(adrs.len(), 1);
    assert_eq!(adrs[0].number, 1);
}

#[tokio::test]
async fn test_init_repository_nextgen_mode() {
    let (client, temp) = setup_uninitialized_client().await;

    let result = client
        .call_tool_text("init_repository", json!({"nextgen": true}))
        .await
        .unwrap();
    let init: serde_json::Value = serde_json::from_str(&result).unwrap();

    assert_eq!(init["mode"], "nextgen");
    assert!(
        init["config_path"].as_str().unwrap().ends_with("adrs.toml"),
        "nextgen mode writes adrs.toml, got {}",
        init["config_path"]
    );
    assert!(temp.path().join("adrs.toml").exists());

    // get_repository_info agrees the session is now nextgen.
    let info: serde_json::Value = serde_json::from_str(
        &client
            .call_tool_text("get_repository_info", json!({}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(info["mode"], "nextgen");
}

#[tokio::test]
async fn test_init_repository_custom_adr_dir() {
    let (client, temp) = setup_uninitialized_client().await;

    let result = client
        .call_tool_text("init_repository", json!({"adr_dir": "docs/decisions"}))
        .await
        .unwrap();
    let init: serde_json::Value = serde_json::from_str(&result).unwrap();

    assert_eq!(init["adr_directory"], "docs/decisions");
    assert!(temp.path().join("docs/decisions").is_dir());
}

#[tokio::test]
async fn test_init_repository_repeat_reuses_existing() {
    let (client, temp) = setup_uninitialized_client().await;

    client
        .call_tool_text("init_repository", json!({}))
        .await
        .unwrap();

    let config_before = std::fs::read_to_string(temp.path().join(".adr-dir")).unwrap();

    // Same as CLI `adrs init`: a second call succeeds and leaves a matching
    // config in place. `nextgen` does not convert `.adr-dir` into `adrs.toml`.
    let repeat = client
        .call_tool_text("init_repository", json!({"nextgen": true}))
        .await
        .unwrap();
    let init: serde_json::Value = serde_json::from_str(&repeat).unwrap();
    assert_eq!(
        std::path::Path::new(init["config_path"].as_str().unwrap())
            .file_name()
            .unwrap()
            .to_string_lossy(),
        ".adr-dir",
        "reuse must report the existing config, got {}",
        init["config_path"]
    );

    assert!(
        !temp.path().join("adrs.toml").exists(),
        "repeat must not write a new config"
    );
    assert_eq!(
        std::fs::read_to_string(temp.path().join(".adr-dir")).unwrap(),
        config_before,
        "repeat must not modify existing config"
    );
}

#[tokio::test]
async fn test_init_repository_reuses_preinitialized() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool_text("init_repository", json!({}))
        .await
        .unwrap();
    let init: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert!(
        init["config_path"].is_string(),
        "init on an existing repository should reuse it, got {result}"
    );
}

#[tokio::test]
async fn test_init_repository_reuses_existing_toml_files() {
    // CLI `init` is idempotent (#358); MCP `init_repository` matches that.
    // A pre-existing `adrs.toml` or `.adrs.toml` is reused with or without
    // nextgen, and the file is left byte-for-byte unchanged.
    for (filename, nextgen) in [
        ("adrs.toml", false),
        ("adrs.toml", true),
        (".adrs.toml", false),
        (".adrs.toml", true),
    ] {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(temp.path().join("doc/adr")).unwrap();
        let original = "adr_dir = \"doc/adr\"\n";
        std::fs::write(temp.path().join(filename), original).unwrap();
        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();

        let result = client
            .call_tool_text("init_repository", json!({ "nextgen": nextgen }))
            .await
            .unwrap();
        let init: serde_json::Value = serde_json::from_str(&result).unwrap();
        let reported = std::path::Path::new(init["config_path"].as_str().unwrap())
            .file_name()
            .unwrap()
            .to_string_lossy();
        assert_eq!(
            reported, filename,
            "{filename} nextgen={nextgen} should report that file, got {}",
            init["config_path"]
        );
        assert_eq!(
            std::fs::read_to_string(temp.path().join(filename)).unwrap(),
            original,
            "{filename} nextgen={nextgen} must not be rewritten"
        );
        assert!(
            !temp.path().join(".adr-dir").exists(),
            "reuse must not write .adr-dir"
        );
        if filename == ".adrs.toml" {
            assert!(
                !temp.path().join("adrs.toml").exists(),
                "reuse of .adrs.toml must not write adrs.toml"
            );
        }
    }

    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(temp.path().join("doc/adr")).unwrap();
    std::fs::write(temp.path().join("adrs.toml"), "adr_dir = \"doc/adr\"\n").unwrap();
    std::fs::write(temp.path().join(".adrs.toml"), "adr_dir = \"doc/adr\"\n").unwrap();
    let router = build_router(temp.path().to_path_buf());
    let transport = ChannelTransport::new(router);
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    let result = client
        .call_tool_text("init_repository", json!({}))
        .await
        .unwrap();
    let init: serde_json::Value = serde_json::from_str(&result).unwrap();
    let reported = std::path::Path::new(init["config_path"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_string_lossy();
    assert_eq!(
        reported, "adrs.toml",
        "both TOML files: reuse should report adrs.toml, got {}",
        init["config_path"]
    );
    assert!(
        temp.path().join(".adrs.toml").exists(),
        "shadowed .adrs.toml must be left in place"
    );
    assert!(!temp.path().join(".adr-dir").exists());
}

#[tokio::test]
async fn test_init_repository_preserves_a_non_default_adr_dir() {
    // With `adr_dir` omitted, init must resolve it from the config already
    // present rather than substituting the `doc/adr` default. Substituting
    // it fails `Repository::init`'s reuse check, and init then deletes the
    // config and re-points the repository at `doc/adr`, orphaning the ADRs.
    //
    // Every other fixture in this file uses the default directory, which is
    // why this path went uncovered.
    for nextgen in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let original = "adr_dir = \"docs/decisions\"\ndefault_status = \"accepted\"\n";
        std::fs::write(temp.path().join("adrs.toml"), original).unwrap();
        std::fs::create_dir_all(temp.path().join("docs/decisions")).unwrap();
        std::fs::write(
            temp.path().join("docs/decisions/0001-real.md"),
            "# 1. Real\n",
        )
        .unwrap();

        let router = build_router(temp.path().to_path_buf());
        let transport = ChannelTransport::new(router);
        let client = McpClient::connect(transport).await.unwrap();
        client.initialize("test-client", "1.0.0").await.unwrap();
        client
            .call_tool_text("init_repository", json!({ "nextgen": nextgen }))
            .await
            .unwrap();

        assert_eq!(
            std::fs::read_to_string(temp.path().join("adrs.toml")).ok(),
            Some(original.to_string()),
            "nextgen={nextgen}: adrs.toml must survive init untouched"
        );
        assert!(
            !temp.path().join(".adr-dir").exists(),
            "nextgen={nextgen}: init must not re-point the repository at doc/adr"
        );
        assert!(
            !temp.path().join("doc/adr").exists(),
            "nextgen={nextgen}: init must not create the default directory"
        );
    }
}

#[tokio::test]
async fn test_init_repository_preserves_a_legacy_adr_dir_file() {
    // The plain adr-tools layout: `.adr-dir` naming a non-default directory.
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(".adr-dir"), "docs/adr").unwrap();
    std::fs::create_dir_all(temp.path().join("docs/adr")).unwrap();
    std::fs::write(temp.path().join("docs/adr/0001-real.md"), "# 1. Real\n").unwrap();

    let router = build_router(temp.path().to_path_buf());
    let transport = ChannelTransport::new(router);
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    client
        .call_tool_text("init_repository", json!({}))
        .await
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(temp.path().join(".adr-dir")).unwrap(),
        "docs/adr",
        ".adr-dir must still name the configured directory"
    );
    assert!(
        !temp.path().join("doc/adr").exists(),
        "init must not create the default directory alongside it"
    );
}

#[tokio::test]
async fn test_init_repository_preserves_a_non_default_hidden_toml() {
    // Same guarantee for the `.adrs.toml` name this PR introduced.
    let temp = tempfile::tempdir().unwrap();
    let original = "adr_dir = \"docs/decisions\"\n";
    std::fs::write(temp.path().join(".adrs.toml"), original).unwrap();
    std::fs::create_dir_all(temp.path().join("docs/decisions")).unwrap();

    let router = build_router(temp.path().to_path_buf());
    let transport = ChannelTransport::new(router);
    let client = McpClient::connect(transport).await.unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();
    client
        .call_tool_text("init_repository", json!({}))
        .await
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(temp.path().join(".adrs.toml")).ok(),
        Some(original.to_string()),
        ".adrs.toml must survive init untouched"
    );
    assert!(!temp.path().join(".adr-dir").exists());
    assert!(!temp.path().join("doc/adr").exists());
}

#[tokio::test]
async fn test_init_repository_rejects_parent_traversal() {
    let (client, temp) = setup_uninitialized_client().await;
    let result = client
        .call_tool("init_repository", json!({"adr_dir": "../escape"}))
        .await
        .unwrap();
    assert!(
        result.is_error,
        "adr_dir escaping the root must be rejected"
    );
    assert!(
        !temp.path().join(".adr-dir").exists(),
        "rejected init must not write config"
    );
}

#[tokio::test]
async fn test_init_repository_rejects_absolute_adr_dir() {
    // POSIX-style absolute paths ("/etc") and paths with a leading
    // separator ("\\etc") must be rejected on every platform, even where
    // `Path::is_absolute` does not treat them as absolute (Windows).
    for dir in ["/etc/adr", "\\etc\\adr"] {
        let (client, _tmp) = setup_uninitialized_client().await;
        let result = client
            .call_tool("init_repository", json!({ "adr_dir": dir }))
            .await
            .unwrap();
        assert!(result.is_error, "absolute adr_dir must be rejected: {dir}");
    }
}

#[tokio::test]
async fn test_full_session_works_after_init() {
    let (client, _tmp) = setup_uninitialized_client().await;

    client
        .call_tool_text("init_repository", json!({}))
        .await
        .unwrap();

    // Create and read back an ADR without restarting the server.
    let created: serde_json::Value = serde_json::from_str(
        &client
            .call_tool_text("create_adr", json!({"title": "Use PostgreSQL"}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(created["number"], 2);

    let adr: AdrDetail = serde_json::from_str(
        &client
            .call_tool_text("get_adr", json!({"number": 2}))
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(adr.title, "Use PostgreSQL");
}

#[tokio::test]
async fn test_init_repository_refuses_to_repoint_existing_repo() {
    let (client, tmp) = setup_client(false).await;
    let before = std::fs::read_to_string(tmp.path().join(".adr-dir")).unwrap();

    let result = client
        .call_tool("init_repository", json!({"adr_dir": "other/adr"}))
        .await
        .unwrap();
    assert!(result.is_error, "re-pointing an initialized repo must fail");
    assert!(
        result.all_text().contains("doc/adr"),
        "{}",
        result.all_text()
    );
    assert_eq!(
        std::fs::read_to_string(tmp.path().join(".adr-dir")).unwrap(),
        before
    );
    assert!(!tmp.path().join("other").exists());

    // Same directory is still idempotent.
    let result = client
        .call_tool("init_repository", json!({"adr_dir": "doc/adr"}))
        .await
        .unwrap();
    assert!(!result.is_error, "{}", result.all_text());
}

#[tokio::test]
async fn test_init_repository_warns_on_mode_mismatch() {
    let (client, _tmp) = setup_client(false).await;
    let result = client
        .call_tool_text("init_repository", json!({"nextgen": true}))
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&result).unwrap();
    assert_eq!(value["mode"], "compatible");
    assert_eq!(value["warnings"].as_array().unwrap().len(), 1, "{result}");
}

#[tokio::test]
async fn test_uninitialized_error_names_the_init_tool() {
    let (client, _tmp) = setup_uninitialized_client().await;
    let result = client.call_tool("list_adrs", json!({})).await.unwrap();
    assert!(result.is_error);
    assert!(
        result.all_text().contains("init_repository"),
        "{}",
        result.all_text()
    );
    // The error must not read as an instruction to initialize on the
    // agent's own: the plugin skill says to ask the user first (#488).
    assert!(
        result.all_text().contains("Ask the user"),
        "{}",
        result.all_text()
    );
}

#[tokio::test]
async fn test_broken_config_above_the_root_is_reported() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join(".git")).unwrap();
    std::fs::write(temp.path().join("adrs.toml"), "adr_dir = [unclosed\n").unwrap();
    let sub = temp.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let router = build_router(sub);
    let client = McpClient::connect(ChannelTransport::new(router))
        .await
        .unwrap();
    client.initialize("test-client", "1.0.0").await.unwrap();

    let result = client.call_tool("list_adrs", json!({})).await.unwrap();
    assert!(result.is_error);
    assert!(
        result.all_text().contains("could not be loaded"),
        "{}",
        result.all_text()
    );
}

#[tokio::test]
async fn test_open_repo_explains_a_missing_adr_dir_and_a_parent_repository() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join(".adr-dir"), "missing").unwrap();
    let state = AdrState::new(temp.path().to_path_buf(), false);
    let err = state.open_repo().unwrap_err();
    assert!(err.contains("does not exist"), "{err}");

    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join(".git")).unwrap();
    adrs_core::Repository::init(temp.path(), None, false).unwrap();
    let sub = temp.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let state = AdrState::new(sub.clone(), false);
    let err = state.open_repo().unwrap_err();
    assert!(err.contains("Restart the server"), "{err}");

    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("file"), "").unwrap();
    std::fs::write(temp.path().join(".adr-dir"), "file").unwrap();
    let err = AdrState::new(temp.path().to_path_buf(), false)
        .open_repo()
        .unwrap_err();
    assert!(err.contains("is not a directory"), "{err}");

    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join(".git")).unwrap();
    let err = AdrState::new(temp.path().join("missing"), false)
        .open_repo()
        .unwrap_err();
    assert!(err.contains("the directory does not exist"), "{err}");
}
