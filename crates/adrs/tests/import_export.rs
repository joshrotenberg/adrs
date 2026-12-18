//! CLI tests for `import json`, `export json` and `new --link`.

mod common;

use assert_fs::TempDir;
use assert_fs::prelude::*;
use common::adrs;
use predicates::prelude::*;
use serde_json::Value;

/// A repository with ADR 1 (from init), ADR 2 and ADR 3, where 3 amends 1.
fn source_repo() -> TempDir {
    let temp = TempDir::new().unwrap();
    temp.child(".git").create_dir_all().unwrap();
    adrs()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success();
    for (title, link) in [
        ("Use Rust", None),
        ("Use Cargo", Some("1:Amends:Amended by")),
    ] {
        let mut cmd = adrs();
        cmd.current_dir(temp.path()).args(["new", "--no-edit"]);
        if let Some(link) = link {
            cmd.args(["--link", link]);
        }
        cmd.arg(title).assert().success();
    }
    temp
}

fn export(dir: &TempDir, args: &[&str]) -> Value {
    let output = adrs()
        .current_dir(dir.path())
        .args(["export", "json"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

/// An initialized repository to import into.
fn target_repo() -> TempDir {
    let temp = TempDir::new().unwrap();
    temp.child(".git").create_dir_all().unwrap();
    adrs()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success();
    temp
}

fn adr_files(dir: &TempDir) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir.path().join("doc/adr"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ============================================================================
// export json
// ============================================================================

#[test]
fn export_single_adr_by_number() {
    let src = source_repo();
    let adr = export(&src, &["2"]);
    assert_eq!(adr["number"], 2);
    assert_eq!(adr["title"], "Use Rust");
    assert!(adr["context"].is_string());
}

#[test]
fn export_unknown_number_fails() {
    let src = source_repo();
    adrs()
        .current_dir(src.path())
        .args(["export", "json", "99"])
        .assert()
        .failure();
}

#[test]
fn export_is_one_line_unless_pretty() {
    let src = source_repo();
    let compact = adrs()
        .current_dir(src.path())
        .args(["export", "json"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&compact.stdout)
            .trim()
            .lines()
            .count(),
        1
    );

    let pretty = adrs()
        .current_dir(src.path())
        .args(["export", "json", "--pretty"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&pretty.stdout).lines().count() > 1);
}

#[test]
fn export_metadata_only_leaves_out_content() {
    let src = source_repo();
    let doc = export(&src, &["--metadata-only"]);
    let adrs = doc["adrs"].as_array().unwrap();
    assert_eq!(adrs.len(), 3);
    for adr in adrs {
        assert!(adr.get("number").is_some());
        assert!(adr.get("context").is_none(), "{adr}");
        assert!(adr.get("decision").is_none(), "{adr}");
    }
}

#[test]
fn export_dir_reads_a_directory_without_a_repository() {
    let src = source_repo();
    let elsewhere = TempDir::new().unwrap();
    let doc = export(
        &elsewhere,
        &["--dir", src.path().join("doc/adr").to_str().unwrap()],
    );
    assert_eq!(doc["adrs"].as_array().unwrap().len(), 3);
}

// ============================================================================
// import json
// ============================================================================

fn exported_file(src: &TempDir) -> std::path::PathBuf {
    let path = src.path().join("export.json");
    std::fs::write(&path, export(src, &[]).to_string()).unwrap();
    path
}

#[test]
fn import_dry_run_writes_nothing() {
    let src = source_repo();
    let file = exported_file(&src);
    let dst = target_repo();

    adrs()
        .current_dir(dst.path())
        .args(["import", "json", "--dry-run"])
        .arg(&file)
        .assert()
        .success()
        .stdout(predicate::str::contains("Dry run"))
        .stdout(predicate::str::contains("Would import 2 ADR(s)"));

    assert_eq!(adr_files(&dst), ["0001-record-architecture-decisions.md"]);
}

#[test]
fn import_from_stdin_skips_existing_files() {
    let src = source_repo();
    let json = export(&src, &[]).to_string();
    let dst = target_repo();

    adrs()
        .current_dir(dst.path())
        .args(["import", "json", "-"])
        .write_stdin(json)
        .assert()
        .success()
        .stdout(predicate::str::contains("Imported 2 ADR(s)"))
        .stdout(predicate::str::contains(
            "Skipped 0001-record-architecture-decisions.md: file already exists",
        ));

    assert_eq!(
        adr_files(&dst),
        [
            "0001-record-architecture-decisions.md",
            "0002-use-rust.md",
            "0003-use-cargo.md"
        ]
    );
}

#[test]
fn import_overwrite_replaces_existing_files() {
    let src = source_repo();
    let file = exported_file(&src);
    let dst = target_repo();
    let first = dst.child("doc/adr/0001-record-architecture-decisions.md");
    first.write_str("# 1. Replaced locally\n").unwrap();

    adrs()
        .current_dir(dst.path())
        .args(["import", "json", "--overwrite"])
        .arg(&file)
        .assert()
        .success()
        .stdout(predicate::str::contains("Imported 3 ADR(s)"));

    first.assert(predicate::str::contains("Record architecture decisions"));
}

#[test]
fn import_renumber_appends_and_rewrites_links() {
    let src = source_repo();
    let file = exported_file(&src);
    let dst = target_repo();

    adrs()
        .current_dir(dst.path())
        .args(["import", "json", "--renumber"])
        .arg(&file)
        .assert()
        .success()
        .stdout(predicate::str::contains("renumbered"));

    assert_eq!(
        adr_files(&dst),
        [
            "0001-record-architecture-decisions.md",
            "0002-record-architecture-decisions.md",
            "0003-use-rust.md",
            "0004-use-cargo.md"
        ]
    );
    // "Use Cargo" amended source ADR 1, which is now ADR 2.
    let imported = export(&dst, &["4"]);
    let links = imported["links"].as_array().unwrap();
    assert!(
        links.iter().any(|l| l["target"] == 2),
        "links not renumbered: {links:?}"
    );
}

#[test]
fn import_invalid_json_fails() {
    let dst = target_repo();
    adrs()
        .current_dir(dst.path())
        .args(["import", "json", "-"])
        .write_stdin("not json")
        .assert()
        .failure();
}

// ============================================================================
// new --link
// ============================================================================

#[test]
fn new_link_writes_both_directions() {
    let src = source_repo();
    let amended = export(&src, &["1"]);
    let links = amended["links"].as_array().unwrap();
    assert!(
        links.iter().any(|l| l["target"] == 3),
        "ADR 1 has no link back to 3: {links:?}"
    );
}

#[test]
fn new_link_rejects_a_malformed_spec_and_writes_nothing() {
    let src = source_repo();
    for spec in ["1:Amends", "x:Amends:Amended by", "1::Amended by"] {
        adrs()
            .current_dir(src.path())
            .args(["new", "--no-edit", "--link", spec, "Bad link"])
            .assert()
            .failure()
            .stderr(predicate::str::contains("Invalid --link"));
    }
    assert_eq!(adr_files(&src).len(), 3);
}

#[test]
fn new_link_to_a_missing_adr_writes_nothing() {
    let src = source_repo();
    adrs()
        .current_dir(src.path())
        .args([
            "new",
            "--no-edit",
            "--link",
            "9:Amends:Amended by",
            "Dangling",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("ADR 9 not found"));
    assert_eq!(adr_files(&src).len(), 3);
}

#[test]
fn new_link_with_a_hyphenated_custom_kind_reads_back() {
    let src = source_repo();
    adrs()
        .current_dir(src.path())
        .args([
            "new",
            "--no-edit",
            "--link",
            "1:depends-on:required-by",
            "Custom",
        ])
        .assert()
        .success();

    let custom = export(&src, &["4"]);
    let links = custom["links"].as_array().unwrap();
    assert!(
        links.iter().any(|l| l["target"] == 1),
        "ADR 4 lost its link: {links:?}"
    );
    let first = export(&src, &["1"]);
    let links = first["links"].as_array().unwrap();
    assert!(
        links.iter().any(|l| l["target"] == 4),
        "ADR 1 lost its link back: {links:?}"
    );
}
