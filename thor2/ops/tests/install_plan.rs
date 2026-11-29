//! Proof that install settles the user's plan from Claude Code's own file,
//! records it with its source in the mode sidecar, and lets the user correct
//! it with `--set-plan`. All against a throwaway home folder.

use serve::plan::{read, Plan, PlanSource};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn install(home: &Path, args: &[&str]) -> Output {
    let repo = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_install"))
        .current_dir(repo.path())
        .args(args)
        .env("HOME", home)
        .env("USERPROFILE", home).env_remove("CLAUDE_CONFIG_DIR")
        .env("LOCALAPPDATA", home.join("localappdata"))
        .env("GIT_CONFIG_GLOBAL", home.join(".gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
}

fn db_of(home: &Path) -> PathBuf {
    home.join("localappdata").join("thor2").join("thor.db")
}

fn claude_json(home: &Path, body: &str) {
    std::fs::write(home.join(".claude.json"), body).unwrap();
}

#[test]
fn a_max_tier_in_claude_codes_file_is_recorded_as_detected_max() {
    let home = tempfile::tempdir().unwrap();
    claude_json(home.path(), r#"{"oauthAccount":{"organizationRateLimitTier":"default_claude_max_20x"}}"#);
    let out = install(home.path(), &["--no-mcp"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("plan: Claude Code says your plan is Max"), "{stdout}");
    assert_eq!(read(&db_of(home.path())), Some((Plan::Max, PlanSource::Detected)));
}

/// 4.8: where Claude Code is told to keep its files (`CLAUDE_CONFIG_DIR`), the
/// installer writes the hooks there and reads the plan from the state file there.
/// It used to use `~/.claude` and `~/.claude.json` whatever the variable said, so
/// THOR was installed in a place Claude Code never read.
#[test]
fn a_config_folder_named_by_claude_config_dir_gets_the_hooks_and_is_where_the_plan_is_read() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join("my-claude-config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join(".claude.json"), r#"{"oauthAccount":{"organizationRateLimitTier":"default_claude_max_20x"}}"#).unwrap();
    let repo = tempfile::tempdir().unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_install"))
        .current_dir(repo.path())
        .arg("--no-mcp")
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("LOCALAPPDATA", home.path().join("localappdata"))
        .env("GIT_CONFIG_GLOBAL", home.path().join(".gitconfig"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("CLAUDE_CONFIG_DIR", &config)
        .output()
        .unwrap();

    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let hooks = std::fs::read_to_string(config.join("settings.json")).expect("the hooks go where Claude Code reads them");
    assert!(hooks.contains("SessionStart"), "{hooks}");
    assert!(!home.path().join(".claude").join("settings.json").exists(), "nothing is written into the home folder's own .claude");
    assert!(stdout.contains("plan: Claude Code says your plan is Max"), "the plan is read from the state file in the config folder: {stdout}");
}

#[test]
fn another_tier_or_no_file_at_all_means_a_small_plan_and_says_so() {
    let home = tempfile::tempdir().unwrap();
    claude_json(home.path(), r#"{"oauthAccount":{"organizationRateLimitTier":"default_claude_pro"}}"#);
    let out = install(home.path(), &["--no-mcp"]);
    assert!(out.status.success());
    assert_eq!(read(&db_of(home.path())), Some((Plan::Small, PlanSource::Detected)));

    let bare = tempfile::tempdir().unwrap();
    let out = install(bare.path(), &["--no-mcp"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("do not say which plan you have"), "{stdout}");
    assert_eq!(read(&db_of(bare.path())), Some((Plan::Small, PlanSource::Detected)));
}

#[test]
fn set_plan_records_the_users_answer_and_a_second_install_keeps_it() {
    let home = tempfile::tempdir().unwrap();
    claude_json(home.path(), r#"{"oauthAccount":{"organizationRateLimitTier":"default_claude_max_20x"}}"#);
    install(home.path(), &["--no-mcp"]);
    let db = db_of(home.path());
    let out = install(home.path(), &["--set-plan", "small", "--db", &db.display().to_string()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(read(&db), Some((Plan::Small, PlanSource::Confirmed)), "the file had a tier, so this is a confirmation");
    install(home.path(), &["--no-mcp"]);
    assert_eq!(read(&db), Some((Plan::Small, PlanSource::Confirmed)), "install never overwrites the user's answer");
}

#[test]
fn set_plan_without_a_tier_in_the_file_is_recorded_as_asked_and_a_bad_word_is_refused() {
    let home = tempfile::tempdir().unwrap();
    install(home.path(), &["--no-mcp"]);
    let db = db_of(home.path());
    let out = install(home.path(), &["--set-plan", "max", "--db", &db.display().to_string()]);
    assert!(out.status.success());
    assert_eq!(read(&db), Some((Plan::Max, PlanSource::Asked)));
    let bad = install(home.path(), &["--set-plan", "gold", "--db", &db.display().to_string()]);
    assert_eq!(bad.status.code(), Some(2));
    assert_eq!(read(&db), Some((Plan::Max, PlanSource::Asked)), "a bad word changes nothing");
}

#[test]
fn set_plan_keeps_the_bug_mode() {
    let home = tempfile::tempdir().unwrap();
    install(home.path(), &["--no-mcp"]);
    let db = db_of(home.path());
    install(home.path(), &["--set-mode", "test", "--db", &db.display().to_string()]);
    install(home.path(), &["--set-plan", "max", "--db", &db.display().to_string()]);
    assert_eq!(serve::thor_bugs::read_mode(&db), Some(serve::bug_report::Mode::Test));
}

#[test]
fn the_weekly_check_switch_is_written_alone_and_a_second_install_keeps_it() {
    let home = tempfile::tempdir().unwrap();
    install(home.path(), &["--no-mcp"]);
    let db = db_of(home.path());
    assert!(serve::plan::weekly_check_on(&db), "on by default");
    let out = install(home.path(), &["--set-weekly-check", "off", "--db", &db.display().to_string()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!serve::plan::weekly_check_on(&db));
    install(home.path(), &["--no-mcp"]);
    assert!(!serve::plan::weekly_check_on(&db), "a plain install never switches it back on");
    let bad = install(home.path(), &["--set-weekly-check", "sometimes", "--db", &db.display().to_string()]);
    assert_eq!(bad.status.code(), Some(2));
    install(home.path(), &["--set-weekly-check", "on", "--db", &db.display().to_string()]);
    assert!(serve::plan::weekly_check_on(&db));
}

#[test]
fn switched_off_bug_reporting_stays_off_through_a_second_install() {
    let home = tempfile::tempdir().unwrap();
    install(home.path(), &["--no-mcp"]);
    let db = db_of(home.path());
    assert_eq!(serve::thor_bugs::read_mode(&db), Some(serve::bug_report::Mode::Release));
    let out = install(home.path(), &["--set-mode", "off", "--db", &db.display().to_string()]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(serve::thor_bugs::read_mode(&db), None, "nothing is offered");
    let again = install(home.path(), &["--no-mcp"]);
    assert!(String::from_utf8_lossy(&again.stdout).contains("bug reporting is switched off"), "{}", String::from_utf8_lossy(&again.stdout));
    assert_eq!(serve::thor_bugs::read_mode(&db), None, "a plain install does not turn it back on");
    install(home.path(), &["--set-mode", "release", "--db", &db.display().to_string()]);
    assert_eq!(serve::thor_bugs::read_mode(&db), Some(serve::bug_report::Mode::Release), "only his word turns it back on");
}

#[test]
fn a_second_install_says_the_plan_is_already_there_and_changes_nothing() {
    let home = tempfile::tempdir().unwrap();
    let first = install(home.path(), &["--no-mcp"]);
    assert!(String::from_utf8_lossy(&first.stdout).contains("+ plan:"), "{}", String::from_utf8_lossy(&first.stdout));
    let second = install(home.path(), &["--no-mcp"]);
    let stdout = String::from_utf8_lossy(&second.stdout);
    assert!(stdout.contains("= plan already"), "{stdout}");
    assert!(!stdout.contains("+ plan:"), "a repeat run must add nothing: {stdout}");
}
