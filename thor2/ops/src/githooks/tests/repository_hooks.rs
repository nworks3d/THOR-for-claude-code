use super::*;

/// End to end with real git: events outside the first nine. A
/// repository's own `pre-merge-commit` and `reference-transaction` hooks
/// still run under the machine-wide hooks folder.
#[test]
fn a_repositorys_own_pre_merge_commit_and_reference_transaction_hooks_still_run() {
    let repo = GateRepo::new();
    let log = repo.root.path().join("client-hooks.log");
    let hooks = repo.repo().join(".git").join("hooks");
    write_hook(&hooks.join("pre-merge-commit"), &format!("#!/bin/sh\necho pre-merge-commit >> \"{}\"\nexit 0\n", slashes(&log)));
    write_hook(&hooks.join("reference-transaction"), &format!("#!/bin/sh\ncat > /dev/null\necho \"reference-transaction $1\" >> \"{}\"\nexit 0\n", slashes(&log)));
    repo.write("a.txt", b"one");
    repo.stage_all();
    assert!(repo.commit("one").status.success());
    repo.git_ok(&["checkout", "--quiet", "-b", "side"]);
    repo.write("b.txt", b"two");
    repo.stage_all();
    assert!(repo.commit("two").status.success());
    repo.git_ok(&["checkout", "--quiet", "-"]);
    repo.write("c.txt", b"three");
    repo.stage_all();
    assert!(repo.commit("three").status.success());

    repo.git_ok(&["merge", "--quiet", "--no-ff", "--no-edit", "side"]);

    let seen = fs::read_to_string(&log).unwrap_or_default();
    assert!(seen.lines().any(|l| l == "pre-merge-commit"), "the repository's pre-merge-commit hook never ran: {seen:?}");
    assert!(seen.lines().any(|l| l == "reference-transaction committed"), "the repository's reference-transaction hook never ran: {seen:?}");
}

/// 12.5, the server side: a repository that receives pushes keeps its own
/// `pre-receive`, `update`, `post-receive` and `post-update` hooks.
#[test]
fn a_repositorys_own_server_side_hooks_still_run_when_it_receives_a_push() {
    let repo = GateRepo::new();
    let remote = repo.root.path().join("remote.git");
    repo.git_ok(&["init", "--bare", "--quiet", &slashes(&remote)]);
    // The receiving repository sees the same machine-wide setting as the pusher.
    repo.git_ok(&["-C", &slashes(&remote), "config", "core.hooksPath", &slashes(&repo.hooks())]);
    let log = repo.root.path().join("server-hooks.log");
    let events = ["pre-receive", "update", "post-receive", "post-update"];
    for event in events {
        write_hook(&remote.join("hooks").join(event), &format!("#!/bin/sh\ncat > /dev/null\necho {event} >> \"{}\"\nexit 0\n", slashes(&log)));
    }
    repo.write("a.txt", b"one");
    repo.stage_all();
    assert!(repo.commit("one").status.success());

    repo.git_ok(&["push", "--quiet", &slashes(&remote), "HEAD:refs/heads/main"]);

    let seen = fs::read_to_string(&log).unwrap_or_default();
    for event in events {
        assert!(seen.lines().any(|l| l == event), "the receiving repository's own {event} hook never ran: {seen:?}");
    }
}

/// End to end with real git: the shared hooks are the MACHINE-wide
/// setting, and a repository's own `core.hooksPath` wins over it. In such a
/// repository none of THOR's hooks run (no media check, no refresh of the
/// code reading) and the repository's own folder is the one that is used.
/// README.md, AGENTS.md and docs/WHAT-THOR-DOES.md say so; this is the
/// behaviour they describe.
#[test]
fn a_repository_with_its_own_hooks_path_is_not_served_by_the_shared_hooks() {
    let repo = GateRepo::new();
    // The machine-wide setting, the way the installer writes it. The repository
    // itself sets nothing yet (the fixture's own line is taken out again).
    repo.git_ok(&["config", "--global", "core.hooksPath", &slashes(&repo.hooks())]);
    repo.git_ok(&["config", "--local", "--unset", "core.hooksPath"]);
    let origin = String::from_utf8_lossy(&repo.git(&["config", "--show-origin", "core.hooksPath"]).stdout).to_string();
    assert!(!origin.contains(".git/config"), "the machine-wide setting should be the one in force: {origin}");
    repo.write("clip.mp4", b"not really a video");
    repo.stage_all();
    assert_refused(&repo.commit("under the shared hooks"));

    // The repository sets its own hooks folder, as a tool that manages hooks would.
    let own = repo.root.path().join("own-hooks");
    let marker = repo.root.path().join("own-hook-ran.txt");
    write_hook(&own.join("pre-commit"), &format!("#!/bin/sh\necho ran >> \"{}\"\nexit 0\n", slashes(&marker)));
    repo.git_ok(&["config", "--local", "core.hooksPath", &slashes(&own)]);
    let origin = String::from_utf8_lossy(&repo.git(&["config", "--show-origin", "core.hooksPath"]).stdout).to_string();
    assert!(origin.contains(".git/config"), "the pages tell people to look for the repository's own config here: {origin}");

    let out = repo.commit("under its own hooks folder");
    assert!(out.status.success(), "THOR's media check ran in a repository with its own hooks folder: {}", stderr_of(&out));
    assert!(marker.exists(), "the repository's own hook did not run");
}
