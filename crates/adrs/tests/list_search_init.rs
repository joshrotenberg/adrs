//! CLI tests for `list --long`, `list --since/--until`,
//! `search --case-sensitive` and `init` over existing ADRs.

mod common;

use assert_fs::TempDir;
use assert_fs::prelude::*;
use common::adrs;
use predicates::prelude::*;

/// A repository with ADR 1 (from init), "Use Postgres" (2) and
/// "use postgres replicas" (3). ADR 2 is dated 2020-01-15.
fn repo() -> TempDir {
    let temp = TempDir::new().unwrap();
    temp.child(".git").create_dir_all().unwrap();
    adrs()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success();
    for title in ["Use Postgres", "use postgres replicas"] {
        adrs()
            .current_dir(temp.path())
            .args(["new", "--no-edit", title])
            .assert()
            .success();
    }
    let path = temp.path().join("doc/adr/0002-use-postgres.md");
    let content = std::fs::read_to_string(&path).unwrap();
    let dated: String = content
        .lines()
        .map(|line| {
            if line.starts_with("Date:") {
                "Date: 2020-01-15".to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&path, dated + "\n").unwrap();
    temp
}

/// Every file in the ADR directory with its contents, sorted by name.
fn snapshot(dir: &TempDir) -> Vec<(String, String)> {
    let mut files: Vec<_> = std::fs::read_dir(dir.path().join("doc/adr"))
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read_to_string(e.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn list_long_shows_number_status_date_and_title() {
    let temp = repo();
    adrs()
        .current_dir(temp.path())
        .args(["list", "--long"])
        .assert()
        .success()
        .stdout(
            predicate::str::is_match(
                r"(?m)^\s*1\s+Accepted\s+\d{4}-\d{2}-\d{2}\s+Record architecture decisions$",
            )
            .unwrap(),
        )
        .stdout(
            predicate::str::is_match(r"(?m)^\s*2\s+Proposed\s+2020-01-15\s+Use Postgres$").unwrap(),
        );
}

#[test]
fn list_since_and_until_filter_by_date() {
    let temp = repo();
    adrs()
        .current_dir(temp.path())
        .args(["list", "--until", "2020-12-31"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0002-use-postgres.md"))
        .stdout(predicate::str::contains("0001-").not())
        .stdout(predicate::str::contains("0003-").not());
    adrs()
        .current_dir(temp.path())
        .args(["list", "--since", "2021-01-01"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0002-").not())
        .stdout(predicate::str::contains(
            "0001-record-architecture-decisions.md",
        ))
        .stdout(predicate::str::contains("0003-use-postgres-replicas.md"));
}

#[test]
fn search_is_case_insensitive_unless_asked() {
    let temp = repo();
    adrs()
        .current_dir(temp.path())
        .args(["search", "Postgres"])
        .assert()
        .success()
        .stdout(predicate::str::contains("2. Use Postgres"))
        .stdout(predicate::str::contains("3. use postgres replicas"));
    adrs()
        .current_dir(temp.path())
        .args(["search", "--case-sensitive", "Postgres"])
        .assert()
        .success()
        .stdout(predicate::str::contains("2. Use Postgres"))
        .stdout(predicate::str::contains("replicas").not());
}

#[test]
fn list_and_search_refuse_an_unknown_status_filter() {
    let temp = repo();
    for args in [
        vec!["list", "--status", "acepted"],
        vec!["search", "--status", "acepted", "postgres"],
    ] {
        adrs()
            .current_dir(temp.path())
            .args(&args)
            .assert()
            .failure()
            .stderr(predicate::str::contains("Unknown status 'acepted'"));
    }
    // Built-in statuses work even when no ADR has them, and so does a
    // custom status that an ADR uses.
    adrs()
        .current_dir(temp.path())
        .args(["list", "--status", "rejected"])
        .assert()
        .success()
        .stdout("");
    adrs()
        .current_dir(temp.path())
        .args(["status", "3", "On hold"])
        .assert()
        .success();
    adrs()
        .current_dir(temp.path())
        .args(["list", "--status", "on hold"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0003-use-postgres-replicas.md"));
}

#[test]
fn init_over_existing_adrs_keeps_them_and_reports_the_count() {
    let temp = repo();
    std::fs::remove_file(temp.path().join(".adr-dir")).unwrap();
    let before = snapshot(&temp);
    adrs()
        .current_dir(temp.path())
        .arg("init")
        .assert()
        .success()
        .stdout(predicate::str::contains("3 existing ADRs found"));
    assert_eq!(before, snapshot(&temp));
}
