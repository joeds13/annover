//! Runs the real binary in a throwaway repository.

use std::path::Path;
use std::process::Command;

fn run(program: &str, args: &[&str], dir: &Path) -> String {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("CI", "true") // annover mostly runs in workflows
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn bump_updates_commits_and_tags() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let git = |args: &[&str]| run("git", args, dir);
    let annover = |args: &[&str]| run(env!("CARGO_BIN_EXE_annover"), args, dir);

    git(&["init", "--initial-branch=main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    std::fs::write(dir.join("VERSION"), "0\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "--message", "first"]);

    let next = annover(&["next"]);
    annover(&["bump", "--no-push"]);

    assert_eq!(annover(&["current"]), next);
    assert_eq!(git(&["describe", "--tags", "--exact-match"]), next);
    let version = std::fs::read_to_string(dir.join("VERSION")).unwrap();
    assert_eq!(version.trim(), next);
    assert_eq!(git(&["status", "--porcelain"]), "");
}
