//! Scenario tests - end-to-end workflows simulating real user behavior.
//!
//! These tests exercise complete user workflows rather than individual commands,
//! catching integration issues that unit tests might miss.

mod common;

use assert_fs::TempDir;
use assert_fs::prelude::*;
use common::adrs;
use predicates::prelude::*;
use std::fs;

// ============================================================================
// Scenario: New Project Setup
// ============================================================================

/// User initializes a new project and creates their first few ADRs.
#[test]
fn scenario_new_project_setup() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Verify .adr-dir was created
    let adr_dir_file = temp.child(".adr-dir");
    adr_dir_file.assert(predicate::path::exists());
    adr_dir_file.assert(predicate::str::contains("doc/adr"));

    // Verify initial ADR exists
    let first_adr = temp.child("doc/adr/0001-record-architecture-decisions.md");
    first_adr.assert(predicate::path::exists());

    // Step 2: List shows the initial ADR (outputs file paths)
    adrs()
        .current_dir(temp.path())
        .args(["list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "0001-record-architecture-decisions.md",
        ));

    // Step 3: Create a second ADR
    adrs()
        .current_dir(temp.path())
        .args(["new", "Use PostgreSQL for persistence"])
        .env("EDITOR", "true")
        .assert()
        .success();

    let second_adr = temp.child("doc/adr/0002-use-postgresql-for-persistence.md");
    second_adr.assert(predicate::path::exists());

    // Step 4: List shows both ADRs
    adrs()
        .current_dir(temp.path())
        .args(["list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "0001-record-architecture-decisions.md",
        ))
        .stdout(predicate::str::contains(
            "0002-use-postgresql-for-persistence.md",
        ));

    // Step 5: Config shows correct state
    adrs()
        .current_dir(temp.path())
        .args(["config"])
        .assert()
        .success()
        .stdout(predicate::str::contains("doc/adr"));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Superseding a Decision
// ============================================================================

/// User creates an ADR, then later supersedes it with a new decision.
#[test]
fn scenario_supersede_decision() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize and create initial ADR
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Use MySQL for persistence"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Verify ADR 2 exists with Proposed status
    let mysql_adr = temp.child("doc/adr/0002-use-mysql-for-persistence.md");
    mysql_adr.assert(predicate::path::exists());
    let mysql_content = fs::read_to_string(mysql_adr.path()).unwrap();
    assert!(mysql_content.contains("Proposed"));

    // Step 1: Create superseding ADR
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--supersedes",
            "2",
            "Use PostgreSQL instead of MySQL",
        ])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 2: Verify new ADR exists and has functional supersedes link
    let postgres_adr = temp.child("doc/adr/0003-use-postgresql-instead-of-mysql.md");
    postgres_adr.assert(predicate::path::exists());
    let postgres_content = fs::read_to_string(postgres_adr.path()).unwrap();
    assert!(
        postgres_content.contains(
            "Supersedes [2. Use MySQL for persistence](0002-use-mysql-for-persistence.md)"
        ),
        "New ADR should contain functional 'Supersedes' link. Got:\n{postgres_content}"
    );

    // Step 3: Verify old ADR has functional superseded-by link
    let mysql_content_after = fs::read_to_string(mysql_adr.path()).unwrap();
    assert!(
        mysql_content_after.contains("Superseded"),
        "Old ADR should have 'Superseded' status"
    );
    assert!(
        mysql_content_after.contains("Superseded by [3. Use PostgreSQL instead of MySQL](0003-use-postgresql-instead-of-mysql.md)"),
        "Old ADR should have functional 'Superseded by' link. Got:\n{mysql_content_after}"
    );

    // Step 4: List shows all ADRs (file paths)
    adrs()
        .current_dir(temp.path())
        .args(["list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "0002-use-mysql-for-persistence.md",
        ))
        .stdout(predicate::str::contains(
            "0003-use-postgresql-instead-of-mysql.md",
        ));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Linking Related Decisions
// ============================================================================

/// User creates multiple ADRs and links them together.
#[test]
fn scenario_link_decisions() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize and create two ADRs
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Use REST API"])
        .env("EDITOR", "true")
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Use JSON for API responses"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 1: Link ADR 3 to ADR 2
    adrs()
        .current_dir(temp.path())
        .args(["link", "3", "Extends", "2", "Extended by"])
        .assert()
        .success();

    // Step 2: Verify ADR 3 has the forward link
    let json_adr = temp.child("doc/adr/0003-use-json-for-api-responses.md");
    let json_content = fs::read_to_string(json_adr.path()).unwrap();
    assert!(
        json_content.contains("Extends"),
        "ADR 3 should contain 'Extends' link"
    );

    // Step 3: Verify ADR 2 has the reverse link
    let rest_adr = temp.child("doc/adr/0002-use-rest-api.md");
    let rest_content = fs::read_to_string(rest_adr.path()).unwrap();
    assert!(
        rest_content.contains("Extended by"),
        "ADR 2 should contain 'Extended by' link"
    );

    temp.close().unwrap();
}

/// User links two ADRs using simplified syntax (reverse link auto-derived).
#[test]
fn scenario_link_simplified_syntax() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize and create two ADRs
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Original decision"])
        .env("EDITOR", "true")
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Updated decision"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 1: Link ADR 3 supersedes ADR 2 (without specifying reverse link)
    adrs()
        .current_dir(temp.path())
        .args(["link", "3", "Supersedes", "2"])
        .assert()
        .success();

    // Step 2: Verify ADR 3 has the forward link
    let adr3 = temp.child("doc/adr/0003-updated-decision.md");
    let adr3_content = fs::read_to_string(adr3.path()).unwrap();
    assert!(
        adr3_content.contains("Supersedes"),
        "ADR 3 should contain 'Supersedes' link"
    );

    // Step 3: Verify ADR 2 has the auto-derived reverse link
    let adr2 = temp.child("doc/adr/0002-original-decision.md");
    let adr2_content = fs::read_to_string(adr2.path()).unwrap();
    assert!(
        adr2_content.contains("Superseded by"),
        "ADR 2 should contain auto-derived 'Superseded by' link"
    );

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Working from Subdirectory
// ============================================================================

/// User runs commands from a subdirectory of their project.
#[test]
fn scenario_subdirectory_workflow() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize in root
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Create a subdirectory structure
    let src_dir = temp.child("src/components");
    src_dir.create_dir_all().unwrap();

    // Step 1: Create ADR from subdirectory
    adrs()
        .current_dir(src_dir.path())
        .args(["new", "Component architecture"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Verify ADR was created in correct location (project root's doc/adr)
    let adr = temp.child("doc/adr/0002-component-architecture.md");
    adr.assert(predicate::path::exists());

    // Step 2: List from subdirectory
    adrs()
        .current_dir(src_dir.path())
        .args(["list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0002-component-architecture.md"));

    // Step 3: Config from subdirectory shows project root
    adrs()
        .current_dir(src_dir.path())
        .args(["config"])
        .assert()
        .success()
        .stdout(predicate::str::contains("doc/adr"));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Generate Documentation
// ============================================================================

/// User generates table of contents and graph after creating several ADRs.
#[test]
fn scenario_generate_documentation() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize and create several ADRs with links
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Use microservices architecture"])
        .env("EDITOR", "true")
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Use Kubernetes for orchestration"])
        .env("EDITOR", "true")
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["link", "3", "Extends", "2", "Extended by"])
        .assert()
        .success();

    // Step 1: Generate table of contents
    let toc_output = adrs()
        .current_dir(temp.path())
        .args(["generate", "toc"])
        .assert()
        .success();

    let toc = String::from_utf8_lossy(&toc_output.get_output().stdout);
    assert!(toc.contains("Record architecture decisions"));
    assert!(toc.contains("Use microservices architecture"));
    assert!(toc.contains("Use Kubernetes for orchestration"));

    // Step 2: Generate graph
    let graph_output = adrs()
        .current_dir(temp.path())
        .args(["generate", "graph"])
        .assert()
        .success();

    let graph = String::from_utf8_lossy(&graph_output.get_output().stdout);
    assert!(graph.contains("digraph"));
    assert!(graph.contains("Extends"));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Custom Directory
// ============================================================================

/// User initializes with a custom ADR directory.
#[test]
fn scenario_custom_directory() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize with custom directory
    adrs()
        .current_dir(temp.path())
        .args(["init", "decisions/arch"])
        .assert()
        .success();

    // Verify .adr-dir points to custom directory
    let adr_dir_file = temp.child(".adr-dir");
    adr_dir_file.assert(predicate::str::contains("decisions/arch"));

    // Verify ADR was created in custom directory
    let first_adr = temp.child("decisions/arch/0001-record-architecture-decisions.md");
    first_adr.assert(predicate::path::exists());

    // Step 2: Create new ADR - should go to custom directory
    adrs()
        .current_dir(temp.path())
        .args(["new", "Custom location test"])
        .env("EDITOR", "true")
        .assert()
        .success();

    let second_adr = temp.child("decisions/arch/0002-custom-location-test.md");
    second_adr.assert(predicate::path::exists());

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Doctor Finds Issues
// ============================================================================

/// User runs doctor to find issues in their ADR repository.
#[test]
fn scenario_doctor_finds_issues() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "First decision"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 1: Doctor should pass on healthy repo
    adrs()
        .current_dir(temp.path())
        .args(["doctor"])
        .assert()
        .success();

    // Step 2: Create a gap in numbering by manually creating ADR 5
    let adr_dir = temp.child("doc/adr");
    fs::write(
        adr_dir.path().join("0005-gap-in-numbering.md"),
        "# 5. Gap in numbering\n\nDate: 2024-01-15\n\n## Status\n\nProposed\n\n## Context\n\nTest\n\n## Decision\n\nTest\n\n## Consequences\n\nTest\n",
    )
    .unwrap();

    // Step 3: Doctor should find the gap (reports as "Missing ADR number X")
    adrs()
        .current_dir(temp.path())
        .args(["doctor"])
        .assert()
        .stdout(predicate::str::contains("Missing ADR number"));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: MADR Format Workflow
// ============================================================================

/// User creates ADRs using MADR format.
#[test]
fn scenario_madr_format() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 1: Create ADR with MADR format
    adrs()
        .current_dir(temp.path())
        .args(["new", "--format", "madr", "Use MADR format for decisions"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 2: Verify MADR structure
    let madr_adr = temp.child("doc/adr/0002-use-madr-format-for-decisions.md");
    madr_adr.assert(predicate::path::exists());
    let content = fs::read_to_string(madr_adr.path()).unwrap();

    // MADR has different section structure
    assert!(
        content.contains("Context and Problem Statement")
            || content.contains("Decision Outcome")
            || content.contains("Considered Options"),
        "MADR format should have MADR-specific sections"
    );

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Config-Driven Template Selection
// ============================================================================

/// User configures template format and variant in adrs.toml and expects
/// `adrs new` to use those settings without CLI flags.
#[test]
fn scenario_config_driven_template() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize with nextgen mode
    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    // Step 2: Write adrs.toml with format=madr, variant=minimal, mode=nextgen
    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "nextgen"

[templates]
format = "madr"
variant = "minimal"
"#,
    )
    .unwrap();

    // Step 3: Verify config shows the template settings
    adrs()
        .current_dir(temp.path())
        .args(["config"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Template format: madr"))
        .stdout(predicate::str::contains("Template variant: minimal"));

    // Step 4: Create ADR without any --format or --variant flags
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Config driven template test"])
        .assert()
        .success();

    // Step 5: Verify the ADR uses MADR minimal template
    let adr = temp.child("doc/adr/0002-config-driven-template-test.md");
    adr.assert(predicate::path::exists());
    let content = fs::read_to_string(adr.path()).unwrap();

    // MADR minimal has these sections
    assert!(
        content.contains("Context and Problem Statement"),
        "Should use MADR format from config"
    );
    assert!(
        content.contains("Considered Options"),
        "Should use MADR format from config"
    );
    assert!(
        content.contains("Decision Outcome"),
        "Should use MADR format from config"
    );
    // MADR minimal does NOT have these sections (that's what makes it "minimal")
    assert!(
        !content.contains("Decision Drivers"),
        "Minimal variant should not include Decision Drivers"
    );
    assert!(
        !content.contains("Pros and Cons"),
        "Minimal variant should not include Pros and Cons"
    );

    // Step 6: CLI flags should still override config
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--no-edit",
            "--format",
            "nygard",
            "CLI override test",
        ])
        .assert()
        .success();

    let override_adr = temp.child("doc/adr/0003-cli-override-test.md");
    override_adr.assert(predicate::path::exists());
    let override_content = fs::read_to_string(override_adr.path()).unwrap();

    // Nygard format has different sections than MADR
    assert!(
        override_content.contains("## Context"),
        "CLI --format flag should override config"
    );
    assert!(
        override_content.contains("## Decision"),
        "CLI --format flag should override config"
    );
    assert!(
        override_content.contains("## Consequences"),
        "CLI --format flag should override config"
    );

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Custom default_status from Config
// ============================================================================

/// User configures default_status in adrs.toml and expects `adrs new`
/// to use it when --status is not provided.
#[test]
fn scenario_config_driven_default_status() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 2: Configure default_status in adrs.toml
    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "compatible"
default_status = "accepted"
"#,
    )
    .unwrap();

    // Step 3: Create ADR without --status
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Config default status test"])
        .assert()
        .success();

    // Step 4: Verify status came from config
    let adr = temp.child("doc/adr/0002-config-default-status-test.md");
    adr.assert(predicate::path::exists());
    let content = fs::read_to_string(adr.path()).unwrap();

    assert!(
        content.contains("## Status\n\nAccepted"),
        "ADR should use configured default status. Got:\n{content}"
    );

    // Step 5: CLI --status still overrides config
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--no-edit",
            "--status",
            "deprecated",
            "CLI status override test",
        ])
        .assert()
        .success();

    let override_adr = temp.child("doc/adr/0003-cli-status-override-test.md");
    let override_content = fs::read_to_string(override_adr.path()).unwrap();
    assert!(
        override_content.contains("## Status\n\nDeprecated"),
        "CLI --status should override config default_status"
    );

    temp.close().unwrap();
}

// ============================================================================
// Scenario: config no_edit = true skips editor
// ============================================================================

/// When no_edit = true in adrs.toml, `adrs new` succeeds without launching
/// an editor. In headless CI there is no TTY, so a successful non-interactive
/// create (without EDITOR set and without --no-edit flag) proves the editor
/// was skipped.
///
/// Note: the editor-OPENS path (no_edit false, no flag) is impractical to
/// assert in headless CI because it would block waiting for user input.
#[test]
fn scenario_config_no_edit_skips_editor() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 2: Write adrs.toml with no_edit = true
    fs::write(
        temp.path().join("adrs.toml"),
        "adr_dir = \"doc/adr\"\nmode = \"compatible\"\nno_edit = true\n",
    )
    .unwrap();

    // Step 3: Create ADR without --no-edit flag; succeeds without editor.
    // No EDITOR env set -- if the editor were launched, this would fail or block.
    adrs()
        .current_dir(temp.path())
        .args(["new", "Config no-edit test"])
        .assert()
        .success();

    // Verify ADR was created
    let adr = temp.child("doc/adr/0002-config-no-edit-test.md");
    adr.assert(predicate::path::exists());

    temp.close().unwrap();
}

/// --no-edit flag works without the config setting.
#[test]
fn scenario_no_edit_flag_without_config() {
    let temp = assert_fs::TempDir::new().unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Flag only no-edit test"])
        .assert()
        .success();

    let adr = temp.child("doc/adr/0002-flag-only-no-edit-test.md");
    adr.assert(predicate::path::exists());

    temp.close().unwrap();
}

/// --no-edit flag and config no_edit = true together are idempotent.
#[test]
fn scenario_no_edit_flag_and_config_together() {
    let temp = assert_fs::TempDir::new().unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    fs::write(
        temp.path().join("adrs.toml"),
        "adr_dir = \"doc/adr\"\nno_edit = true\n",
    )
    .unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Both flag and config no-edit"])
        .assert()
        .success();

    let adr = temp.child("doc/adr/0002-both-flag-and-config-no-edit.md");
    adr.assert(predicate::path::exists());

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Custom Template from Config
// ============================================================================

/// User configures a custom template file in adrs.toml and expects
/// `adrs new` to use it without any CLI flags.
#[test]
fn scenario_custom_template_from_config() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize with nextgen mode
    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    // Step 2: Create a custom template file
    let templates_dir = temp.child("templates");
    templates_dir.create_dir_all().unwrap();
    fs::write(
        temp.path().join("templates/my-adr.md"),
        "# CUSTOM: {{ number }}. {{ title }}\n\nThis is a custom template.\n",
    )
    .unwrap();

    // Step 3: Write adrs.toml pointing to the custom template
    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "ng"

[templates]
custom = "templates/my-adr.md"
"#,
    )
    .unwrap();

    // Step 4: Create ADR — should use the custom template
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Custom template test"])
        .assert()
        .success();

    let adr = temp.child("doc/adr/0002-custom-template-test.md");
    adr.assert(predicate::path::exists());
    let content = fs::read_to_string(adr.path()).unwrap();

    assert!(
        content.contains("CUSTOM: 2. Custom template test"),
        "ADR should use the custom template from config. Got:\n{content}"
    );
    assert!(
        content.contains("This is a custom template."),
        "ADR should contain custom template content"
    );

    // Step 5: CLI --format flag should bypass the custom template
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--no-edit",
            "--format",
            "madr",
            "Override custom test",
        ])
        .assert()
        .success();

    let override_adr = temp.child("doc/adr/0003-override-custom-test.md");
    let override_content = fs::read_to_string(override_adr.path()).unwrap();

    assert!(
        !override_content.contains("CUSTOM:"),
        "CLI --format should bypass custom template"
    );
    assert!(
        override_content.contains("Context and Problem Statement"),
        "Should use MADR format when --format is specified"
    );

    temp.close().unwrap();
}

/// User sets a non-existent custom template path and gets a clear error.
#[test]
fn scenario_missing_custom_template_errors() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize
    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    // Write config pointing to non-existent template
    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "ng"

[templates]
custom = "templates/does-not-exist.md"
"#,
    )
    .unwrap();

    // Creating ADR should fail with a clear error
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Should fail"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("custom template"));

    temp.close().unwrap();
}

/// User sets an invalid format in config and gets a clear error on `adrs new`.
#[test]
fn scenario_invalid_config_format_errors() {
    let temp = assert_fs::TempDir::new().unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "ng"

[templates]
format = "nonexistent_format"
"#,
    )
    .unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Should fail"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Could not load the ADR configuration",
        ))
        .stderr(predicate::str::contains("unknown template format"));

    temp.close().unwrap();
}

/// User sets an invalid variant in config and gets a clear error on `adrs new`.
#[test]
fn scenario_invalid_config_variant_errors() {
    let temp = assert_fs::TempDir::new().unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "ng"

[templates]
variant = "nonexistent_variant"
"#,
    )
    .unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Should fail"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Could not load the ADR configuration",
        ))
        .stderr(predicate::str::contains("unknown template variant"));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Edit Existing ADR
// ============================================================================

/// User edits an existing ADR by number and by fuzzy title match.
#[test]
fn scenario_edit_workflow() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize and create ADRs
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Database selection"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 1: Edit by number (using 'true' as no-op editor)
    adrs()
        .current_dir(temp.path())
        .args(["edit", "2"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 2: Edit by fuzzy title match
    adrs()
        .current_dir(temp.path())
        .args(["edit", "database"])
        .env("EDITOR", "true")
        .assert()
        .success();

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Status Change Workflow
// ============================================================================

/// User creates ADRs and changes their status through the decision lifecycle.
#[test]
fn scenario_status_workflow() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Setup: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 1: Create a new ADR (starts as Proposed)
    adrs()
        .current_dir(temp.path())
        .args(["new", "Use Redis for caching"])
        .env("EDITOR", "true")
        .assert()
        .success();

    let redis_adr = temp.child("doc/adr/0002-use-redis-for-caching.md");
    redis_adr.assert(predicate::path::exists());
    let content = fs::read_to_string(redis_adr.path()).unwrap();
    assert!(
        content.contains("Proposed"),
        "New ADR should start with Proposed status"
    );

    // Step 2: After team review, mark as accepted
    adrs()
        .current_dir(temp.path())
        .args(["status", "2", "accepted"])
        .assert()
        .success()
        .stdout(predicate::str::contains("status changed to Accepted"));

    let content = fs::read_to_string(redis_adr.path()).unwrap();
    assert!(
        content.contains("Accepted"),
        "ADR status should be updated to Accepted"
    );

    // Step 3: Create a better alternative
    adrs()
        .current_dir(temp.path())
        .args(["new", "Use Memcached for caching"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Step 4: Mark old decision as superseded with automatic link
    adrs()
        .current_dir(temp.path())
        .args(["status", "2", "superseded", "--by", "3"])
        .assert()
        .success()
        .stdout(predicate::str::contains("superseded by 3"));

    // Verify old ADR has superseded status and link
    let content = fs::read_to_string(redis_adr.path()).unwrap();
    assert!(
        content.contains("Superseded"),
        "Old ADR should be marked as Superseded"
    );
    assert!(
        content.contains("Superseded by [3."),
        "Old ADR should have superseded-by link"
    );

    // Step 5: Mark new decision as accepted
    adrs()
        .current_dir(temp.path())
        .args(["status", "3", "accepted"])
        .assert()
        .success();

    let memcached_adr = temp.child("doc/adr/0003-use-memcached-for-caching.md");
    let content = fs::read_to_string(memcached_adr.path()).unwrap();
    assert!(content.contains("Accepted"), "New ADR should be Accepted");

    // Step 6: Later decide to deprecate caching altogether
    adrs()
        .current_dir(temp.path())
        .args(["status", "3", "deprecated"])
        .assert()
        .success()
        .stdout(predicate::str::contains("status changed to Deprecated"));

    let content = fs::read_to_string(memcached_adr.path()).unwrap();
    assert!(
        content.contains("Deprecated"),
        "ADR should be marked as Deprecated"
    );

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Config-Driven NextGen Mode (Issue #181)
// ============================================================================

/// User sets mode = "ng" in adrs.toml and expects tags to work without --ng CLI flag.
#[test]
fn scenario_config_ng_mode_enables_tags() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize with --ng
    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    // Step 2: Write adrs.toml with mode = "ng" (no CLI flag needed after this)
    fs::write(
        temp.path().join("adrs.toml"),
        "adr_dir = \"doc/adr\"\nmode = \"ng\"\n",
    )
    .unwrap();

    // Step 3: Create ADR with tags using only config-driven ng mode (NO --ng flag)
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--no-edit",
            "-t",
            "database,infrastructure",
            "Use PostgreSQL",
        ])
        .assert()
        .success();

    // Step 4: Verify the ADR was created with tags and YAML frontmatter
    let content = fs::read_to_string(temp.path().join("doc/adr/0002-use-postgresql.md")).unwrap();
    assert!(
        content.starts_with("---"),
        "Config ng mode should produce YAML frontmatter"
    );
    assert!(
        content.contains("tags:"),
        "Tags should be present in frontmatter"
    );
    assert!(
        content.contains("database"),
        "Tag 'database' should be in frontmatter"
    );
    assert!(
        content.contains("infrastructure"),
        "Tag 'infrastructure' should be in frontmatter"
    );

    // Step 5: List by tag should work
    adrs()
        .current_dir(temp.path())
        .args(["list", "--tag", "database"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0002-use-postgresql.md"));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: --ng Flag Overrides Compatible Mode (Issue #204)
// ============================================================================

/// User has a compatible-mode repo but uses --ng flag to create an ADR with
/// YAML frontmatter. This was broken: --ng only affected tag validation,
/// not template rendering.
#[test]
fn scenario_ng_flag_overrides_compatible_mode() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize in compatible mode (no --ng)
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Verify compatible mode (no adrs.toml, just .adr-dir)
    let first_adr = temp.child("doc/adr/0001-record-architecture-decisions.md");
    let content = fs::read_to_string(first_adr.path()).unwrap();
    assert!(
        !content.starts_with("---"),
        "Compatible mode init should not have frontmatter"
    );

    // Step 2: Create ADR with --ng flag
    adrs()
        .current_dir(temp.path())
        .args(["--ng", "new", "--no-edit", "Use PostgreSQL for persistence"])
        .assert()
        .success();

    // Step 3: Verify the new ADR has YAML frontmatter
    let ng_adr = temp.child("doc/adr/0002-use-postgresql-for-persistence.md");
    let content = fs::read_to_string(ng_adr.path()).unwrap();
    assert!(
        content.starts_with("---\n"),
        "--ng flag should produce YAML frontmatter. Got:\n{content}"
    );
    assert!(
        content.contains("status: proposed"),
        "Frontmatter should contain status field"
    );

    temp.close().unwrap();
}

/// User has a compatible-mode repo and uses --ng flag with tags.
#[test]
fn scenario_ng_flag_with_tags_on_compatible_repo() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Initialize in compatible mode
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Create ADR with --ng flag AND tags
    adrs()
        .current_dir(temp.path())
        .args([
            "--ng",
            "new",
            "--no-edit",
            "-t",
            "database,infrastructure",
            "Use PostgreSQL",
        ])
        .assert()
        .success();

    let content = fs::read_to_string(temp.path().join("doc/adr/0002-use-postgresql.md")).unwrap();
    assert!(
        content.starts_with("---\n"),
        "--ng flag should produce YAML frontmatter"
    );
    assert!(content.contains("tags:"), "Should have tags in frontmatter");
    assert!(content.contains("database"), "Should contain database tag");
    assert!(
        content.contains("infrastructure"),
        "Should contain infrastructure tag"
    );

    temp.close().unwrap();
}

/// User has a compatible-mode repo and uses --ng flag with supersede.
#[test]
fn scenario_ng_flag_supersede_on_compatible_repo() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Initialize in compatible mode and create an ADR
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "Use MySQL"])
        .env("EDITOR", "true")
        .assert()
        .success();

    // Supersede with --ng flag
    adrs()
        .current_dir(temp.path())
        .args([
            "--ng",
            "new",
            "--no-edit",
            "--supersedes",
            "2",
            "Use PostgreSQL instead",
        ])
        .assert()
        .success();

    // New ADR should have frontmatter
    let new_adr = temp.child("doc/adr/0003-use-postgresql-instead.md");
    let content = fs::read_to_string(new_adr.path()).unwrap();
    assert!(
        content.starts_with("---\n"),
        "Superseding ADR with --ng should have frontmatter. Got:\n{content}"
    );

    // Old ADR should still be compatible format (no frontmatter) but updated
    let old_adr = temp.child("doc/adr/0002-use-mysql.md");
    let old_content = fs::read_to_string(old_adr.path()).unwrap();
    assert!(
        !old_content.starts_with("---"),
        "Old compatible-mode ADR should remain without frontmatter"
    );
    assert!(
        old_content.contains("Superseded"),
        "Old ADR should be marked superseded"
    );

    temp.close().unwrap();
}

/// Config mode = "ng" with the alias "nextgen" also works for tags.
#[test]
fn scenario_config_nextgen_alias_enables_tags() {
    let temp = assert_fs::TempDir::new().unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    fs::write(
        temp.path().join("adrs.toml"),
        "adr_dir = \"doc/adr\"\nmode = \"nextgen\"\n",
    )
    .unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "-t", "api", "API Design"])
        .assert()
        .success();

    let content = fs::read_to_string(temp.path().join("doc/adr/0002-api-design.md")).unwrap();
    assert!(content.contains("tags:"));
    assert!(content.contains("api"));

    temp.close().unwrap();
}

/// Tags still require ng mode - should fail in compatible mode.
#[test]
fn scenario_tags_fail_without_ng_mode() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Initialize in compatible mode (no --ng)
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Tags should fail without ng mode
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "-t", "foo", "Should Fail"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("Tags require --ng mode"));

    temp.close().unwrap();
}

/// CLI --ng flag on init creates ng config, so subsequent commands work for tags.
#[test]
fn scenario_ng_init_then_tags_without_flag() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Initialize with --ng (creates ng config)
    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    // Tags should work without --ng flag because config is already ng
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--no-edit",
            "-t",
            "backend",
            "Backend Service Design",
        ])
        .assert()
        .success();

    let content =
        fs::read_to_string(temp.path().join("doc/adr/0002-backend-service-design.md")).unwrap();
    assert!(content.starts_with("---"), "Should have YAML frontmatter");
    assert!(content.contains("tags:"));
    assert!(content.contains("backend"));

    temp.close().unwrap();
}

/// Config ng mode works for multiple ADRs with different tags.
#[test]
fn scenario_config_ng_multiple_tagged_adrs() {
    let temp = assert_fs::TempDir::new().unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    fs::write(
        temp.path().join("adrs.toml"),
        "adr_dir = \"doc/adr\"\nmode = \"ng\"\n",
    )
    .unwrap();

    // Create multiple ADRs with different tags (no --ng flag)
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "-t", "database", "Use PostgreSQL"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "-t", "api,security", "Auth Design"])
        .assert()
        .success();

    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "No Tags ADR"])
        .assert()
        .success();

    // Verify tag filtering
    adrs()
        .current_dir(temp.path())
        .args(["list", "--tag", "database"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0002-use-postgresql.md"))
        .stdout(predicate::str::contains("0003-auth-design.md").not());

    adrs()
        .current_dir(temp.path())
        .args(["list", "--tag", "security"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0003-auth-design.md"))
        .stdout(predicate::str::contains("0002-use-postgresql.md").not());

    temp.close().unwrap();
}

// ============================================================================
// Scenario: String-valued frontmatter fields (issue #216)
// ============================================================================

/// User writes decision-makers as a plain string instead of a YAML list.
/// The ADR should still appear in list and doctor should not report parse errors.
#[test]
fn scenario_string_decision_makers_visible_in_list() {
    let temp = TempDir::new().unwrap();

    // Init with --ng for frontmatter mode
    adrs()
        .current_dir(temp.path())
        .args(["init", "--ng"])
        .assert()
        .success();

    // Write an ADR with decision-makers as a plain string (the reporter's case)
    let content = r#"---
number: 2
status: accepted
date: 2026-03-18
decision-makers: mschoettle
---

# 2. Use Markdown Architectural Decision Records

## Context

We need to record decisions.

## Decision

Use MADR format.

## Consequences

Decisions are recorded.
"#;
    let adr_dir = temp.path().join("doc/adr");
    fs::write(adr_dir.join("0002-use-markdown-adrs.md"), content).unwrap();

    // list should show this ADR
    adrs()
        .current_dir(temp.path())
        .args(["list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0002-use-markdown-adrs.md"));

    // doctor should not report parse-error (other lint rules may still fire)
    adrs()
        .current_dir(temp.path())
        .args(["doctor"])
        .assert()
        .stdout(predicate::str::contains("parse-error").not());

    temp.close().unwrap();
}

/// Doctor reports files with completely unparseable YAML frontmatter.
#[test]
fn scenario_doctor_reports_invalid_frontmatter() {
    let temp = TempDir::new().unwrap();

    adrs()
        .current_dir(temp.path())
        .args(["init", "--ng"])
        .assert()
        .success();

    // Write an ADR with completely broken YAML that fails our parser
    let content = "---\n: :\n---\n\n# 2. Broken\n";
    let adr_dir = temp.path().join("doc/adr");
    fs::write(adr_dir.join("0002-broken.md"), content).unwrap();

    // doctor should report the parse error
    adrs()
        .current_dir(temp.path())
        .args(["doctor"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("parse-error"));

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Custom Template via CLI --template Flag
// ============================================================================

/// User passes --template <path> to adrs new and the custom template is used.
#[test]
fn scenario_custom_template_from_cli_flag() {
    let temp = TempDir::new().unwrap();

    // Step 1: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 2: Write a custom template file
    let templates_dir = temp.child("templates");
    templates_dir.create_dir_all().unwrap();
    fs::write(
        temp.path().join("templates/my-adr.md"),
        "# CLI-CUSTOM: {{ number }}. {{ title }}

Provided via --template flag.
",
    )
    .unwrap();

    // Step 3: Create ADR using --template flag
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--no-edit",
            "--template",
            "templates/my-adr.md",
            "Custom via CLI",
        ])
        .assert()
        .success();

    let adr = temp.child("doc/adr/0002-custom-via-cli.md");
    adr.assert(predicate::path::exists());
    let content = fs::read_to_string(adr.path()).unwrap();

    assert!(
        content.contains("CLI-CUSTOM: 2. Custom via CLI"),
        "ADR should use the CLI-specified custom template. Got:
{content}"
    );
    assert!(
        content.contains("Provided via --template flag."),
        "ADR should contain custom template body"
    );

    temp.close().unwrap();
}

/// When both config custom and --template CLI flag are set, the CLI flag wins.
#[test]
fn scenario_cli_template_flag_overrides_config() {
    let temp = TempDir::new().unwrap();

    // Step 1: Initialize with nextgen mode
    adrs()
        .current_dir(temp.path())
        .args(["--ng", "init"])
        .assert()
        .success();

    // Step 2: Write a config custom template
    let templates_dir = temp.child("templates");
    templates_dir.create_dir_all().unwrap();
    fs::write(
        temp.path().join("templates/config-template.md"),
        "# CONFIG: {{ number }}. {{ title }}

From config.
",
    )
    .unwrap();

    // Step 3: Write a CLI custom template
    fs::write(
        temp.path().join("templates/cli-template.md"),
        "# CLI: {{ number }}. {{ title }}

From CLI flag.
",
    )
    .unwrap();

    // Step 4: Configure config custom template in adrs.toml
    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "ng"

[templates]
custom = "templates/config-template.md"
"#,
    )
    .unwrap();

    // Step 5: Create ADR with --template flag -- should use CLI template, not config
    adrs()
        .current_dir(temp.path())
        .args([
            "new",
            "--no-edit",
            "--template",
            "templates/cli-template.md",
            "CLI Override Test",
        ])
        .assert()
        .success();

    let adr = temp.child("doc/adr/0002-cli-override-test.md");
    adr.assert(predicate::path::exists());
    let content = fs::read_to_string(adr.path()).unwrap();

    assert!(
        content.contains("CLI: 2. CLI Override Test"),
        "CLI --template should override config custom. Got:
{content}"
    );
    assert!(
        !content.contains("CONFIG:"),
        "Config custom template should be bypassed when --template is given"
    );

    temp.close().unwrap();
}

// ============================================================================
// Scenario: Configurable default TOC prefix via [generate].toc_prefix
// ============================================================================

/// When `[generate] toc_prefix` is set in adrs.toml, `adrs generate toc`
/// (with no `--prefix` flag) emits links with that prefix.
#[test]
fn scenario_config_toc_prefix_applies_without_flag() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 2: Create an ADR so there is something to list
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "Config prefix test"])
        .assert()
        .success();

    // Step 3: Set toc_prefix in adrs.toml
    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "compatible"

[generate]
toc_prefix = "./"
"#,
    )
    .unwrap();

    // Step 4: Generate TOC without --prefix; prefix from config should apply
    let output = adrs()
        .current_dir(temp.path())
        .args(["generate", "toc"])
        .output()
        .unwrap();

    let toc = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "generate toc should succeed. stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        toc.contains("./"),
        "TOC links should include config toc_prefix './'. Got:\n{toc}"
    );
    assert!(
        toc.contains("Config prefix test"),
        "TOC should contain the ADR title. Got:\n{toc}"
    );

    temp.close().unwrap();
}

/// When both `[generate] toc_prefix` is set in config and `--prefix` is
/// provided on the CLI, the CLI flag takes precedence.
#[test]
fn scenario_config_toc_prefix_overridden_by_cli_flag() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 2: Create an ADR
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "CLI prefix override test"])
        .assert()
        .success();

    // Step 3: Set toc_prefix in config
    fs::write(
        temp.path().join("adrs.toml"),
        r#"
adr_dir = "doc/adr"
mode = "compatible"

[generate]
toc_prefix = "./"
"#,
    )
    .unwrap();

    // Step 4: Generate TOC with explicit --prefix; CLI wins
    let output = adrs()
        .current_dir(temp.path())
        .args(["generate", "toc", "--prefix", "wiki/"])
        .output()
        .unwrap();

    let toc = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "generate toc should succeed. stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        toc.contains("wiki/"),
        "CLI --prefix should override config toc_prefix. Got:\n{toc}"
    );
    assert!(
        !toc.contains("(./"),
        "Config toc_prefix should be suppressed when --prefix is given. Got:\n{toc}"
    );

    temp.close().unwrap();
}

/// When neither `[generate] toc_prefix` nor `--prefix` is set, TOC links
/// use no prefix (just the filename).
#[test]
fn scenario_config_toc_prefix_absent_uses_default() {
    let temp = assert_fs::TempDir::new().unwrap();

    // Step 1: Initialize repository
    adrs()
        .current_dir(temp.path())
        .args(["init"])
        .assert()
        .success();

    // Step 2: Create an ADR
    adrs()
        .current_dir(temp.path())
        .args(["new", "--no-edit", "No prefix test"])
        .assert()
        .success();

    // Step 3: Generate TOC with no config and no --prefix
    let output = adrs()
        .current_dir(temp.path())
        .args(["generate", "toc"])
        .output()
        .unwrap();

    let toc = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "generate toc should succeed. stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The link should be directly to the filename with no prefix
    assert!(
        toc.contains("(0002-no-prefix-test.md)"),
        "TOC links should use bare filename when no prefix is set. Got:\n{toc}"
    );

    temp.close().unwrap();
}
