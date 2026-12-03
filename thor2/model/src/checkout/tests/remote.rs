use super::*;

#[test]
fn two_spellings_of_one_remote_read_the_same() {
    let same = [
        "https://example.invalid/Owner/Repo.git",
        "https://user:secret@EXAMPLE.invalid/owner/repo/",
        "ssh://git@example.invalid:22/owner/repo.git",
        "git@example.invalid:owner/repo.git",
        "example.invalid:owner/repo",
    ];
    for url in same {
        assert_eq!(normalise_remote(url).as_deref(), Some("example.invalid/owner/repo"), "{url}");
    }
    assert_ne!(normalise_remote("https://example.invalid/owner/other.git"), normalise_remote(same[0]));
    assert_ne!(normalise_remote("https://example.invalid/other/repo.git"), normalise_remote(same[0]));
}

#[test]
fn a_local_path_names_no_remote() {
    for url in ["/srv/git/repo.git", "../repo", "C:/work/repo", r"C:\work\repo","file:///srv/repo.git", "", "https://example.invalid"] {
        assert_eq!(normalise_remote(url), None, "{url:?}");
    }
}

/// Points git's global config at an empty file for the whole test binary, so the rewrites
/// `remote_urls` reads from the user's own `~/.gitconfig` never reach an expected list.
fn without_the_users_git_config() {
    static EMPTY: std::sync::OnceLock<tempfile::NamedTempFile> = std::sync::OnceLock::new();
    let file = EMPTY.get_or_init(|| tempfile::NamedTempFile::new().unwrap());
    std::env::set_var("GIT_CONFIG_GLOBAL", file.path());
}

#[test]
fn remote_urls_come_from_the_config_file_alone() {
    without_the_users_git_config();
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".git")).unwrap();
    std::fs::write(
        tmp.path().join(".git/config"),
        "[core]\n\turl = not-a-remote\n[remote \"origin\"]\n\turl = https://example.invalid/o/r.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n[remote \"nas\"]\n\tPushURL = \"git@example.invalid:o/r.git\" # backup\n[branch \"main\"]\n\turl = nope\n",
    )
    .unwrap();
    assert_eq!(remote_urls(tmp.path()), vec!["https://example.invalid/o/r.git", "git@example.invalid:o/r.git"]);
    assert!(remote_urls(&tmp.path().join("not-there")).is_empty());
}

/// A remote rewritten with `url.<base>.insteadOf` is listed as written and
/// as git reads it, so a clone reached through the rewritten address still
/// matches the project that holds the other spelling.
#[test]
fn a_rewritten_remote_is_listed_as_git_reads_it_too() {
    without_the_users_git_config();
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".git")).unwrap();
    std::fs::write(
        tmp.path().join(".git/config"),
        "[url \"git@example.invalid:\"]\n\tinsteadOf = https://example.invalid/\n[url \"git@example.invalid:org/\"]\n\tInsteadOf = https://example.invalid/org/\n[remote \"origin\"]\n\turl = https://example.invalid/org/repo.git\n[remote \"other\"]\n\turl = https://elsewhere.invalid/x/y.git\n",
    )
    .unwrap();
    let urls = remote_urls(tmp.path());
    assert_eq!(
        urls,
        vec!["https://example.invalid/org/repo.git", "git@example.invalid:org/repo.git", "https://elsewhere.invalid/x/y.git"],
        "the longest prefix wins, and an address no rewrite starts is listed once"
    );
    assert_eq!(normalise_remote(&urls[1]).as_deref(), Some("example.invalid/org/repo"));
    // Pure helpers.
    assert_eq!(
        rewrite_remotes(vec!["gh:o/r".to_string()], &[("gh:".to_string(), "https://example.invalid/".to_string())]),
        vec!["gh:o/r", "https://example.invalid/o/r"]
    );
    assert_eq!(url_rewrites("[url \"b\"]\n\tpushInsteadOf = p\n[core]\n\tinsteadOf = nope\n"), vec![("p".to_string(), "b".to_string())]);
}

fn scopes(list: &[(&str, i64)]) -> Vec<(String, i64)> {
    list.iter().map(|(name, n)| (name.to_string(), *n)).collect()
}

/// Case, spaces and hyphens are one name; nothing else is folded.
#[test]
fn spaces_hyphens_and_case_are_one_project_name() {
    assert_eq!(project_match_key("Acme tool tracking"), "acme-tool-tracking");
    assert_eq!(project_match_key("Acme-tool-tracking"), "acme-tool-tracking");
    assert_eq!(project_match_key("  acme  Tool--Tracking "), "acme-tool-tracking");
    assert_ne!(project_match_key("acme_tool_tracking"), project_match_key("acme-tool-tracking"), "an underscore is another name");
    assert!(same_project_name("Sensor Board", "sensor-board"));
    assert!(!same_project_name("Sensor Board", "Acme Shop"));
    assert!(!same_project_name("", ""), "an empty name is nobody's");
    assert_eq!(project_match_key(" - "), "");
}

/// The exact spelling wins; else the spelling with most items; no match is
/// genuinely new; nothing is invented.
#[test]
fn a_name_is_matched_to_the_scope_that_already_exists() {
    let held = scopes(&[("Acme-tool-tracking", 40), ("Acme tool tracking", 12), ("Investments", 5)]);
    assert_eq!(existing_scope_for(&held, "Acme tool tracking").as_deref(), Some("Acme tool tracking"), "the exact spelling is kept");
    assert_eq!(existing_scope_for(&held, "acme TOOL tracking").as_deref(), Some("Acme-tool-tracking"), "the spelling with most items");
    assert_eq!(existing_scope_for(&held, "investments").as_deref(), Some("Investments"));
    assert_eq!(existing_scope_for(&held, "Board"), None);
    assert_eq!(existing_scope_for(&[], "anything"), None);
    let tied = scopes(&[("b c", 3), ("b-c", 3)]);
    assert_eq!(existing_scope_for(&tied, "B  C").as_deref(), Some("b c"), "a tie goes to the first by name");
}

/// Existing scopes that differ only that way are found; the rest are not.
#[test]
fn scopes_that_differ_only_in_case_spaces_or_hyphens_are_grouped() {
    let held = scopes(&[("Acme-tool-tracking", 40), ("Acme tool tracking", 12), ("Investments", 5), ("Acme-Shop", 9), ("acme shop", 1), ("acme-shop", 2)]);
    let groups = split_scopes(&held);
    assert_eq!(groups.len(), 2, "{groups:?}");
    let names = |g: &[(String, i64)]| g.iter().map(|(n, _)| n.clone()).collect::<Vec<String>>();
    assert!(groups.iter().any(|g| names(g) == ["Acme tool tracking", "Acme-tool-tracking"]), "{groups:?}");
    assert!(groups.iter().any(|g| names(g) == ["Acme-Shop", "acme shop", "acme-shop"]), "{groups:?}");
    assert!(split_scopes(&scopes(&[("a", 1), ("b", 1)])).is_empty());
}

/// A folder is resolved to the project that already exists, whatever its
/// own spelling; a plain folder with no marker and no repository belongs
/// to the project of its own name; and with nothing told, the folder's own
/// name stands, as it always did.
#[test]
fn a_folder_resolves_to_the_existing_spelling_and_a_new_split_cannot_open() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("Acme tool tracking");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let plain = dir.path().join("Sensor-Board");
    fs::create_dir_all(&plain).unwrap();
    let unknown = dir.path().join("Something else");
    fs::create_dir_all(&unknown).unwrap();

    // Nothing told: the folder's own answer.
    use_known_scopes(Vec::new());
    assert_eq!(resolve_project(&repo).as_deref(), Some("Acme tool tracking"));
    assert_eq!(resolve_project(&plain), None, "a plain folder is no project by name alone");

    use_known_scopes(scopes(&[("Acme-tool-tracking", 40), ("sensor board", 7)]));
    assert_eq!(resolve_project(&repo).as_deref(), Some("Acme-tool-tracking"), "no second scope: the existing spelling");
    assert_eq!(resolve_project(&plain).as_deref(), Some("sensor board"), "a plain folder named like a scope belongs to it");
    assert_eq!(resolve_project(&unknown), None, "a plain folder named like nothing stays no project");
    fs::write(repo.join(MARKER_FILE_NAME), "Acme Tool Tracking\n").unwrap();
    assert_eq!(resolve_project(&repo).as_deref(), Some("Acme-tool-tracking"), "a marker is matched too");
    assert_eq!(folder_own_name(&repo).as_deref(), Some("Acme Tool Tracking"), "the folder's own name is still readable");

    // A registered working copy is still the project's, spelled either way.
    assert!(validate_checkout(&repo, "Acme-tool-tracking").is_ok());
    assert!(validate_checkout(&repo, "acme tool tracking").is_ok(), "the same project spelled another way");
    assert!(matches!(validate_checkout(&repo, "Investments"), Err(RootProblem::ResolvesTo(_, Some(_)))), "another project is still refused");

    use_known_scopes(Vec::new());
}
