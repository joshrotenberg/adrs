//! Helpers shared by the CLI integration tests.

use assert_cmd::{Command, cargo_bin_cmd};
use std::path::Path;

/// Get a command for the adrs binary, isolated from the caller's environment.
///
/// Configuration and editor variables are removed, and the directories searched
/// for a global config point at a path that is never created. A test that needs
/// one of these variables sets it on the returned command.
pub fn adrs() -> Command {
    let no_home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("no-home");

    let mut cmd = cargo_bin_cmd!("adrs");
    cmd.env_remove("ADR_DIRECTORY")
        .env_remove("ADRS_CONFIG")
        .env_remove("VISUAL")
        .env_remove("EDITOR")
        .env("HOME", &no_home)
        .env("XDG_CONFIG_HOME", no_home.join(".config"))
        .env("APPDATA", no_home.join("AppData"));
    cmd
}
