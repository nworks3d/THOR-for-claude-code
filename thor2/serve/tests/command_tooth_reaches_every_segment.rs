//! The door, end to end through the real compiled `serve hook`: a command
//! tooth reaches every segment of a call, reads its literal in that segment's
//! unit on token boundaries, and judges each segment under the project it
//! runs in.
//!
//! A rule bound to `docker exec` refuses the call after `cd /srv &&`, behind
//! `ssh host "..."`, in `$(...)`, in a loop or under `sudo -u root`, not only
//! the bare `docker exec <container> node -e ...`. Commit trailers fed on a
//! heredoc meet every attribution rule. A literal matches on token boundaries
//! only, so `--force` never refuses `--force-with-lease`.
//!
//! RED = a block naming the rule and the literal; GREEN = no decision. Every
//! fixture rule is stored through the real write gate. Each case is judged in
//! process by `guard_verdict::pre_tool`; the first case of every fixture also
//! goes through the real compiled `serve hook --no-record` and must get the
//! same decision, so the door itself is exercised once per test. A case that
//! reads the hook's own output (a served rule, the hook wall, a very deep
//! nest) is spawned.

mod common;
#[path = "common/rules.rs"]
mod rules;
use rules::{forbidden, requires};
#[path = "common/checkout.rs"]
mod checkout;
#[path = "common/named.rs"]
mod named;
use named::named;
#[path = "common/hook.rs"]
mod serve_hook;

use model::item::{Binding, Check, Item, Severity, TargetKind};
use std::cell::Cell;
use std::path::{Path, PathBuf};

fn rule(id: &str, anchors: &[&str], project: Option<&str>, check: Check) -> Item {
    Item {
        bindings: anchors.iter().map(|a| Binding::Target { kind: TargetKind::Command, value: a.to_string() }).collect(),
        severity: Some(Severity::Irreversible),
        project: project.map(str::to_string),
        falsifier: Some(format!("the door fixture rule {id} turns out wrong")),
        check: Some(check),
        ..rules::rule_item(id, &format!("door fixture rule {id}"))
    }
}

/// A checkout folder of `project`: a `.thor-project` marker and an empty
/// `.git` folder (never a real repository: no git runs here).
fn checkout(base: &Path, project: &str) -> PathBuf {
    let dir = checkout::marker_checkout(base, project);
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    dir
}

struct Fixture {
    _tmp: tempfile::TempDir,
    db: PathBuf,
    alpha: PathBuf,
    beta: PathBuf,
    /// Whether the real hook has already been compared with the in-process verdict.
    door_checked: Cell<bool>,
}

/// A store holding `items` (through the real write gate) beside two
/// checkouts, `alpha` and `beta`.
fn fixture(items: &[Item]) -> Fixture {
    let tmp = tempfile::Builder::new().prefix("door").tempdir().unwrap();
    let alpha = checkout(tmp.path(), "alpha");
    let beta = checkout(tmp.path(), "beta");
    let store_dir = tmp.path().join("store");
    std::fs::create_dir_all(&store_dir).unwrap();
    let db = store_dir.join("thor.db");
    let mut store = thor_core::event_store::EventStore::new(&db).unwrap();
    for item in items {
        model::store::declare(&mut store, "door", "door", "door-fixture", &named(item))
            .unwrap_or_else(|e| panic!("the write gate refused fixture {}: {e:?}", item.id));
    }
    Fixture { _tmp: tmp, db, alpha, beta, door_checked: Cell::new(false) }
}

const SESSION: &str = "door-session";

/// Run the real `serve hook --no-record` on one call; returns stdout.
fn hook(fx: &Fixture, cwd: &Path, tool: &str, command: &str) -> String {
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": SESSION,
        "cwd": cwd.to_string_lossy(),
        "tool_name": tool,
        "tool_input": {"command": command},
    });
    serve_hook::hook(&fx.db).arg("--no-record").run(payload).stdout_ok()
}

/// The reason `guard_verdict::pre_tool` refuses the call with, resolving the
/// session's project and root the way the hook does before it asks.
fn judged(fx: &Fixture, cwd: &Path, tool: &str, command: &str) -> Option<String> {
    let store = thor_core::event_store::EventStore::open_read_only(&fx.db).unwrap();
    let folder = serve::project::resolve_project(cwd);
    let project = serve::project::session_project(&fx.db, SESSION, Some(cwd));
    let root = serve::project::guard_root(&store, Some(cwd), folder.as_deref(), project.as_deref());
    let input = serde_json::json!({ "command": command });
    let judgement = serve::guard_verdict::pre_tool(&store, tool, Some(&input), project.as_deref(), root.as_deref(), Some(cwd), None);
    judgement.verdict.map(|v| v.reason)
}

/// The refusal reason of a call: judged in process, and for the first call of
/// a fixture also run through the real hook, which must say the same.
fn refusal(fx: &Fixture, cwd: &Path, tool: &str, command: &str) -> Option<String> {
    let reason = judged(fx, cwd, tool, command);
    if !fx.door_checked.replace(true) {
        let out = hook(fx, cwd, tool, command);
        assert_eq!(block_reason(&out), reason, "the hook and pre_tool must decide alike on {command:?}\n{out}");
    }
    reason
}

fn block_reason(out: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
    (v.get("decision") == Some(&serde_json::json!("block"))).then(|| v["reason"].as_str().unwrap_or("").to_string())
}

fn assert_red(reason: Option<String>, command: &str, id: &str, literal: &str) {
    let reason = reason.unwrap_or_else(|| panic!("must be refused: {command:?}"));
    assert!(reason.contains(&format!("[THOR] rule {id} ")), "must name {id}: {reason}");
    assert!(reason.contains(literal), "must name the matched {literal:?}: {reason}");
}

fn red(fx: &Fixture, cwd: &Path, tool: &str, command: &str, id: &str, literal: &str) {
    assert_red(refusal(fx, cwd, tool, command), command, id, literal);
}

fn green(fx: &Fixture, cwd: &Path, tool: &str, command: &str) {
    let reason = refusal(fx, cwd, tool, command);
    assert!(reason.is_none(), "must pass: {command:?}\n{reason:?}");
}

/// `red` through the real hook alone, for a call too deep to judge on a test thread.
fn red_by_hook(fx: &Fixture, cwd: &Path, tool: &str, command: &str, id: &str, literal: &str) {
    assert_red(block_reason(&hook(fx, cwd, tool, command)), command, id, literal);
}

/// `green` through the real hook alone.
fn green_by_hook(fx: &Fixture, cwd: &Path, tool: &str, command: &str) {
    let out = hook(fx, cwd, tool, command);
    assert!(block_reason(&out).is_none(), "must pass: {command:?}\n{out}");
}

// ---------------------------------------------------- compound shapes

#[test]
fn the_prod_container_rule_reaches_every_compound_shape() {
    let fx = fixture(&[rule(
        "door-prod",
        &["docker exec"],
        None,
        forbidden(&["acme-prod node -e", "acme-prod node --input-type=module"]),
    )]);
    let a = fx.alpha.clone();
    for cmd in [
        "cd /srv && docker exec acme-prod node -e \"1\"",
        "docker ps; docker exec acme-prod node -e \"1\"",
        "cd /srv\ndocker exec acme-prod node -e \"1\"",
        "echo x | docker exec -i acme-prod node -e \"1\"",
        "ssh nas \"docker exec acme-prod node -e 'console.log(1)'\"",
        "ssh -p 2222 admin@nas 'sudo docker exec acme-prod node -e \"1\"'",
        "bash -lc 'cd /x && docker exec acme-prod node -e 1'",
        "ssh nas bash -s <<'EOF'\ncd /srv\ndocker exec acme-prod node -e 1\nEOF",
        "x=$(docker exec acme-prod node -e 1)",
        "if docker exec acme-prod node -e 1; then echo ok; fi",
        "(cd /srv && docker exec acme-prod node -e 1)",
        "timeout 30 docker exec acme-prod node -e 1",
        "sudo -u root docker exec acme-prod node -e 1",
    ] {
        red(&fx, &a, "Bash", cmd, "door-prod", "acme-prod node -e");
    }
    for cmd in [
        "docker exec acme-dev node -e \"1\"",
        "echo \"docker exec acme-prod node -e\"",
        "grep -n \"docker exec acme-prod node -e\" notes.md",
        "git commit -m \"doc: never docker exec acme-prod node -e; use scripts\"",
        "cat > notes.md <<'EOF'\nNever: docker exec acme-prod node -e x; ever\nEOF",
        "ssh nas \"grep 'docker exec acme-prod node -e' /var/log/x\"",
        "# docker exec acme-prod node -e\nls",
        "ls # ; docker exec acme-prod node -e x",
        "ssh nas \"echo 'docker exec acme-prod node -e'\"",
        "python - <<'EOF'\nprint('docker exec acme-prod node -e')\nEOF",
        "docker logs acme-prod | grep 'node -e'",
    ] {
        green(&fx, &a, "Bash", cmd);
    }
}

#[test]
fn a_rule_reaches_through_su_script_wsl_parallel_and_docker_exec() {
    let fx = fixture(&[rule("door-push", &["git push"], None, forbidden(&["--force"]))]);
    let a = fx.alpha.clone();
    for cmd in [
        "su -c 'git push --force origin main'",
        "script -qc 'git push --force origin main' /dev/null",
        "wsl -- git push --force origin main",
        "wsl -d Ubuntu -u root git push --force origin main",
        "parallel git push --force origin ::: a b",
        "docker exec -it c git push --force origin main",
    ] {
        red(&fx, &a, "Bash", cmd, "door-push", "--force");
    }
    for cmd in [
        "su -c 'git push origin main'",
        "wsl -- git push --force-with-lease origin main",
        "docker exec c git status",
        "parallel echo --force ::: a b",
    ] {
        green(&fx, &a, "Bash", cmd);
    }
}

#[test]
fn the_reset_rule_reaches_every_spelling_of_git() {
    let fx = fixture(&[rule("door-reset", &["git reset"], None, forbidden(&["--hard"]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "PowerShell", "\"C:/Program Files/Git/git.exe\" reset --hard x", "door-reset", "--hard");
    red(&fx, &a, "Bash", "git -C /srv/x reset --hard", "door-reset", "--hard");
    red(&fx, &a, "Bash", "GIT_DIR=/srv/x git reset --hard origin/main", "door-reset", "--hard");
    // An unquoted path with a space is two words to bash too.
    green(&fx, &a, "Bash", "C:/Program Files/Git/git.exe reset --hard x");
    green(&fx, &a, "Bash", "sudo git pull --ff-only");
}

#[test]
fn the_attribution_rule_reaches_the_real_commit_shapes() {
    let fx = fixture(&[rule(
        "door-attribution",
        &["git commit", "gh pr create"],
        None,
        forbidden(&["Co-Authored-By", "Co-authored-by", "Generated with"]),
    )]);
    let a = fx.alpha.clone();
    for (cmd, literal) in [
        (
            "git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3)\n\nCo-Authored-By: C\nEOF\n)\"",
            "Co-Authored-By",
        ),
        ("git add . && git commit -F - <<'EOF'\nfix\n\nCo-Authored-By: C\nEOF", "Co-Authored-By"),
        ("printf 'fix\\n\\nCo-Authored-By: C' | git commit -F -", "Co-Authored-By"),
        ("cd repo && gh pr create --title t --body \"Generated with X\"", "Generated with"),
        ("git commit -m \"fix\n\nCo-Authored-By: C\"", "Co-Authored-By"),
    ] {
        red(&fx, &a, "Bash", cmd, "door-attribution", literal);
    }
    for cmd in [
        "git add -A && git commit -m \"fix: parser\"",
        "git log --grep \"Co-Authored-By\"",
        // Refused before the door (the literal sat in a later, separate
        // command); the pipeline unit lets it through.
        "git commit -m \"fix\" && git log -1 --format=%B | grep -c \"Co-Authored-By\"",
    ] {
        green(&fx, &a, "Bash", cmd);
    }
}

#[test]
fn the_loop_rule_reaches_the_loop_and_nothing_after_it() {
    let fx = fixture(&[rule("door-loop", &["until", "while", "for"], None, forbidden(&["ssh"]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "cd /x && until ssh nas test -f /x; do sleep 2; done", "door-loop", "ssh");
    red(&fx, &a, "Bash", "for h in a b; do for i in 1 2; do echo $i; done; ssh $h uptime; done", "door-loop", "ssh");
    red(&fx, &a, "PowerShell", "while ($true) { ssh nas uptime; Start-Sleep 5 }", "door-loop", "ssh");
    // Token boundaries: a full path still counts.
    red(&fx, &a, "Bash", "for h in a b; do /usr/bin/ssh $h uptime; done", "door-loop", "ssh");
    green(&fx, &a, "Bash", "for f in *.log; do grep -c ERR \"$f\"; done");
    // Refused before the door: the ssh merely follows the loop.
    green(&fx, &a, "Bash", "for f in a b; do echo $f; done; ssh nas uptime");
    green(&fx, &a, "PowerShell", "foreach ($f in $files) { Get-Item $f }; ssh nas uptime");
    // Token boundaries: `ssh` inside a longer name or a hidden folder.
    green(&fx, &a, "Bash", "for f in sshKey.mjs b.mjs; do node $f; done");
    green(&fx, &a, "Bash", "for k in ~/.ssh/*.pub; do cat $k; done");
}

#[test]
fn a_place_named_by_the_last_cd_travels_with_the_command() {
    let fx = fixture(&[rule("door-place", &["git reset"], None, forbidden(&["acme-prod", "nas-share"]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "cd //nas-share/docker/acme-prod && git reset --hard origin/main", "door-place", "acme-prod");
    green(&fx, &a, "Bash", "cd C:/x/dev/repo && git reset --hard origin/main");
    green(&fx, &a, "Bash", "cd //nas-share/x && cp a b; cd C:/repo && git reset --hard");
}

#[test]
fn the_push_after_a_commit_heredoc_is_its_own_segment() {
    let fx = fixture(&[rule("door-tags", &["git push"], None, forbidden(&["push --tags"]))]);
    let a = fx.alpha.clone();
    red(
        &fx,
        &a,
        "Bash",
        "git add -A && git commit -m \"$(cat <<'EOF'\nIt's fixed (see #3\nEOF\n)\" && git push --tags",
        "door-tags",
        "push --tags",
    );
    // A PowerShell here-string is data.
    green(&fx, &a, "PowerShell", "$m = @'\nit's done; git push --tags\n'@\nSet-Content notes.md $m");
}

#[test]
fn a_literal_matches_only_on_token_boundaries() {
    let fx = fixture(&[rule("door-force", &["git push"], None, forbidden(&["--force"]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "git push --force origin main", "door-force", "--force");
    red(&fx, &a, "Bash", "git push --force=true origin main", "door-force", "--force");
    green(&fx, &a, "Bash", "git push --force-with-lease origin main");
    // Not refused, but still SERVED: serving reads the same segments, so the
    // rule is put in front of a push after a `cd` as well as a bare one.
    for cmd in ["git push --force-with-lease origin main", "cd repo && git push origin main"] {
        let out = hook(&fx, &a, "Bash", cmd);
        assert!(block_reason(&out).is_none() && out.contains("[door-force]"), "must be served, not refused: {cmd}\n{out}");
    }
    let out = hook(&fx, &a, "Bash", "echo git push --force");
    assert!(!out.contains("door-force"), "a mention is not a push: {out}");
}

#[test]
fn an_exe_anchor_reaches_only_its_own_program() {
    let fx = fixture(&[rule("door-exe", &["install.exe"], None, forbidden(&["--all"]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "\"C:/x/bin/install.exe\" --all", "door-exe", "--all");
    green(&fx, &a, "Bash", "install -m 644 a b --all");
}

#[test]
fn an_anchor_written_with_quotes_still_reaches_its_own_command() {
    let fx = fixture(&[rule("door-quoted", &["bws run -- 'node server.js'"], Some("alpha"), forbidden(&["--watch"]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "bws run -- 'node server.js' --watch", "door-quoted", "--watch");
    red(&fx, &a, "Bash", "cd /srv && bws run -- 'node server.js' --watch", "door-quoted", "--watch");
}

/// The upload rule never refuses a PowerShell line whose `gh release view` is
/// only a look, even when a LATER command of the line names the release folder.
#[test]
fn the_upload_rule_no_longer_refuses_a_look_followed_by_a_local_copy() {
    let fx = fixture(&[rule("door-upload", &["gh release"], None, forbidden(&["target/release", "target\\release"]))]);
    let a = fx.alpha.clone();
    green(
        &fx,
        &a,
        "PowerShell",
        "gh release view v0.9.11 --repo acme/tool --json tagName; $new = \"C:\\x\\target\\release\\tool.exe\"; Copy-Item $new $dst",
    );
    // The upload itself, in both spellings, is still refused.
    red(&fx, &a, "PowerShell", "gh release upload v1 C:\\x\\target\\release\\tool.exe", "door-upload", "target\\release");
    red(&fx, &a, "Bash", "gh release upload v1 ./target/release/tool.exe", "door-upload", "target/release");
}

// ------------------------------------------------ requires rules

#[test]
fn a_requires_rule_reaches_the_compound_and_ssh_shapes() {
    let fx = fixture(&[
        rule("door-go", &["docker exec acme-prod"], None, requires("docker exec acme-prod", &["go-owner"])),
        rule("door-node-test", &["node --test"], None, requires("node --test", &["--test-reporter", "--test-timeout"])),
        rule("door-dev-compose", &["ssh"], None, requires("-p acme-dev", &["-f docker-compose.dev.yml"])),
    ]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "ssh nas \"docker exec acme-prod ls /app\"", "door-go", "go-owner");
    red(&fx, &a, "Bash", "cd x && docker exec acme-prod ls", "door-go", "go-owner");
    red(&fx, &a, "Bash", "cd server && node --test test/x.test.js", "door-node-test", "--test-reporter");
    red(&fx, &a, "Bash", "ssh admin@host \"cd /srv/app && docker compose -p acme-dev up -d\"", "door-dev-compose", "-p acme-dev");
    for cmd in [
        "ssh nas \"docker exec acme-dev ls /app\"",
        "ssh nas \"docker exec acme-prod ls\" # go-owner 2026-09-28",
        "docker logs acme-prod",
        "echo 'docker exec acme-prod ls'",
        "ssh admin@host \"docker compose -p acme-dev-old logs\"",
        "scp -p acme-dev host:/x .",
        "ssh admin@host uptime",
    ] {
        green(&fx, &a, "Bash", cmd);
    }
}

#[test]
fn a_trigger_inside_a_url_keeps_its_boundary() {
    let fx = fixture(&[rule("door-health", &["curl"], None, requires("/health", &["cb="]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "curl -s http://10.0.0.5:3002/health", "door-health", "/health");
    green(&fx, &a, "Bash", "curl -s http://10.0.0.5:3002/healthz");
}

#[test]
fn a_pure_help_call_is_never_refused_by_a_requires_rule() {
    let fx = fixture(&[rule("door-install-db", &["install.exe"], None, requires("install.exe", &["--db"]))]);
    let a = fx.alpha.clone();
    red(&fx, &a, "Bash", "\"C:/x/bin/install.exe\" --register-root", "door-install-db", "--db");
    red(&fx, &a, "Bash", "cd C:/x && ./install.exe --project demo", "door-install-db", "--db");
    // A call with --help on its own segment runs nothing; the flag on another segment answers nothing.
    green(&fx, &a, "Bash", "install.exe --help --all");
    red(&fx, &a, "Bash", "install.exe --help && install.exe --all", "door-install-db", "--db");
    red(&fx, &a, "Bash", "install.exe --all -- --help", "door-install-db", "--db");
    green(&fx, &a, "Bash", "\"C:/x/bin/install.exe\" --help");
    green(&fx, &a, "Bash", "install.exe -h");
    green(&fx, &a, "Bash", "install -m 644 a b");
}

// ------------------------------------------------ per-segment project

#[test]
fn a_segment_run_in_another_checkout_is_judged_by_that_checkouts_rules() {
    let fx = fixture(&[
        rule("alpha-no-push", &["git push"], Some("alpha"), forbidden(&["git push"])),
        rule("alpha-no-share", &["git reset"], Some("alpha"), forbidden(&["acme-prod", "nas-share"])),
        // beta is a project this store knows: it holds a rule of its own.
        rule("beta-no-force", &["git push"], Some("beta"), forbidden(&["--force"])),
        rule("door-attribution", &["git commit"], None, forbidden(&["Co-Authored-By"])),
    ]);
    let a = fx.alpha.clone();
    let b = fx.beta.clone();
    // Session in alpha: every way of pushing alpha is alpha's business.
    red(&fx, &a, "Bash", "cd ../beta && git -C ../alpha push", "alpha-no-push", "git push");
    red(&fx, &a, "Bash", &format!("cd /tmp && git -C {} push", a.to_string_lossy().replace('\\', "/")), "alpha-no-push", "git push");
    if cfg!(windows) {
        // Git Bash's own spelling of the same folder - from a session in
        // beta, so only reading `/c/...` as `C:/...` finds alpha.
        let unix = a.to_string_lossy().replace('\\', "/");
        let drive = unix[..1].to_lowercase();
        let gitbash = format!("/{drive}{}", &unix[2..]);
        red(&fx, &a, "Bash", &format!("cd /tmp && git -C {gitbash} push"), "alpha-no-push", "git push");
        red(&fx, &fx.beta.clone(), "Bash", &format!("git -C {gitbash} push"), "alpha-no-push", "git push");
        green(&fx, &fx.beta.clone(), "Bash", "git -C . push");
    }
    red(&fx, &a, "Bash", "cd /tmp && git push", "alpha-no-push", "git push");
    red(&fx, &a, "Bash", "cd ../beta && GIT_DIR=../alpha/.git git push", "alpha-no-push", "git push");
    // A network path is never walked: the session's project stays.
    red(&fx, &a, "Bash", "cd //nas-share/docker/acme-prod && git reset --hard", "alpha-no-share", "acme-prod");
    // Pushing beta from an alpha session is beta's business - and beta's
    // own rules apply there.
    green(&fx, &a, "Bash", &format!("cd {} && git push -q origin main", b.to_string_lossy().replace('\\', "/")));
    green(&fx, &a, "Bash", "cd ../beta && git push -q origin main");
    red(&fx, &a, "Bash", "cd ../beta && git push --force origin main", "beta-no-force", "--force");
    // ...and a session in beta pushing beta is too.
    green(&fx, &b, "Bash", "git push -q origin main");
    // A global rule applies wherever the segment runs.
    red(
        &fx,
        &a,
        "Bash",
        &format!("cd {} && git commit -m \"x\n\nCo-Authored-By: C\"", b.to_string_lossy().replace('\\', "/")),
        "door-attribution",
        "Co-Authored-By",
    );
}

/// A command whose effect depends on its folder, run in a folder of no known
/// project, is judged under the session's project. A scratch repository counts
/// as such a folder (its `.git` makes its folder name resolve as a project of
/// its own), and so does a folder whose marker names a project this store has
/// never heard of: neither silences alpha's rules, and alpha's irreversible
/// container rule still refuses there. `git` alone acts on the repository that
/// holds its folder, so a push in such a repository is not a push of alpha. A
/// folder in no repository at all keeps the session's project for git too.
#[test]
fn the_stated_price_a_folder_of_no_known_project_is_judged_under_the_session() {
    let fx = fixture(&[
        rule("alpha-no-push", &["git push"], Some("alpha"), forbidden(&["git push"])),
        rule("alpha-no-prod-node", &["docker exec"], Some("alpha"), forbidden(&["acme-prod node -e"])),
    ]);
    let base = fx.db.parent().unwrap().parent().unwrap().to_path_buf();
    let plain = base.join("plain-folder");
    std::fs::create_dir_all(&plain).unwrap();
    let scratch = base.join("scratch-repo");
    std::fs::create_dir_all(scratch.join(".git")).unwrap();
    let stranger = checkout(&base, "gamma");
    let a = fx.alpha.clone();
    for folder in [&plain, &scratch, &stranger] {
        let folder = folder.to_string_lossy().replace('\\', "/");
        if folder.ends_with("plain-folder") {
            red(&fx, &a, "Bash", &format!("cd {folder} && git push"), "alpha-no-push", "git push");
        } else {
            green(&fx, &a, "Bash", &format!("cd {folder} && git push"));
        }
        red(
            &fx,
            &a,
            "Bash",
            &format!("cd {folder} && docker exec acme-prod node -e 1"),
            "alpha-no-prod-node",
            "acme-prod node -e",
        );
    }
    // A push run in gamma's repository is not alpha's, known or not - and gamma's own rules apply once known.
    let gamma = stranger.to_string_lossy().replace('\\', "/");
    green(&fx, &a, "Bash", &format!("cd {gamma} && git push --force origin main"));
    let mut store = thor_core::event_store::EventStore::open_existing(&fx.db).unwrap();
    model::store::declare(&mut store, "door", "door", "door-fixture", &named(&rule("gamma-no-force", &["git push"], Some("gamma"), forbidden(&["--force"]))))
        .unwrap();
    drop(store);
    green(&fx, &a, "Bash", &format!("cd {gamma} && git push -q origin main"));
    red(&fx, &a, "Bash", &format!("cd {gamma} && git push --force origin main"), "gamma-no-force", "--force");
}

/// A `cd` that did not take effect never moves a command out of the
/// session's project: `(cd ../beta) && git push` pushes alpha, so alpha's push
/// ban refuses it. A `cd` in a subshell ends with it, a `cd` in a pipeline or sent
/// to the background never takes effect, a `cd` after `&&`/`||` or inside an
/// `if` or a loop may not have run, and a `cd` into a folder that is not
/// there fails and leaves the command where it was. Each keeps alpha's rule.
#[test]
fn a_cd_that_did_not_take_effect_never_moves_a_command_out_of_the_session() {
    let fx = fixture(&[
        rule("alpha-no-push", &["git push"], Some("alpha"), forbidden(&["git push"])),
        rule("alpha-no-prod-node", &["docker exec"], Some("alpha"), forbidden(&["acme-prod node -e"])),
        rule("beta-no-force", &["git push"], Some("beta"), forbidden(&["--force"])),
    ]);
    let a = fx.alpha.clone();
    for cmd in [
        "(cd ../beta) && git push",
        "(cd ../beta && ls); git push origin main",
        "cd ../beta | cat; git push",
        "cd ../beta & git push",
        "false && cd ../beta; git push",
        "false && cd ../beta || git push",
        "if false; then cd ../beta; fi; git push",
        "cd ../beta/not-there; git push",
    ] {
        red(&fx, &a, "Bash", cmd, "alpha-no-push", "git push");
    }
    red(&fx, &a, "Bash", "(cd ../beta) && docker exec acme-prod node -e 1", "alpha-no-prod-node", "acme-prod node -e");
    // A cd that certainly took effect still moves the command to beta.
    for cmd in [
        "cd ../beta && git push -q origin main",
        "cd ../beta; git push -q origin main",
        "cd ../beta\ngit push -q origin main",
        "(cd ../beta && git push -q origin main)",
        "cd ../beta || exit 1; git push -q origin main",
    ] {
        green(&fx, &a, "Bash", cmd);
    }
}

/// The place a `cd` names travels with what runs there, into a wrapper too,
/// and ends with the subshell it was typed in: `(cd //nas-share/... && ls) &&
/// git reset --hard` is not refused, because the reset runs outside the share.
#[test]
fn the_place_of_a_cd_reaches_into_a_wrapper_and_ends_with_its_subshell() {
    let fx = fixture(&[rule("door-place", &["git reset"], None, forbidden(&["acme-prod", "nas-share"]))]);
    let a = fx.alpha.clone();
    for cmd in [
        "cd //nas-share/docker/acme-prod && bash -c 'git reset --hard origin/main'",
        "cd //nas-share/docker/acme-prod && x=$(git reset --hard origin/main)",
        "cd //nas-share/docker/acme-prod && bash <<'EOF'\ngit reset --hard origin/main\nEOF",
    ] {
        red(&fx, &a, "Bash", cmd, "door-place", "acme-prod");
    }
    green(&fx, &a, "Bash", "(cd //nas-share/docker/acme-prod && ls) && git reset --hard origin/main");
}

/// A crafted nest of `$(` never crashes the hook (a hook that crashes lets the call through).
/// Through the real hook it exits 0, with the nest before or after the command: a forbidden
/// command next to the nest is still refused by its rule, a nest that names THOR's hook
/// (`serve` and `hook`, no probe flag) is refused by the hook wall, and a nest that names
/// neither passes. A long run of `$(:)` stays far inside the hook's timeout.
#[test]
fn a_crafted_nest_never_crashes_the_hook() {
    let fx = fixture(&[rule("door-prod", &["docker exec"], None, forbidden(&["acme-prod node -e"]))]);
    let a = fx.alpha.clone();
    let bad = "docker exec acme-prod node -e 1";
    let nest = format!(": {}{}", "$(".repeat(20_000), ")".repeat(20_000));
    red_by_hook(&fx, &a, "Bash", &format!("{bad}; {nest}"), "door-prod", "acme-prod node -e");
    red_by_hook(&fx, &a, "Bash", &format!("{nest}; {bad}"), "door-prod", "acme-prod node -e");
    red_by_hook(&fx, &a, "Bash", &format!("{bad}; : {}{}", "<(".repeat(20_000), ")".repeat(20_000)), "door-prod", "acme-prod node -e");
    let started = std::time::Instant::now();
    red_by_hook(&fx, &a, "Bash", &format!(": {}; {bad}", "$(:)".repeat(40_000)), "door-prod", "acme-prod node -e");
    assert!(started.elapsed() < std::time::Duration::from_secs(15), "took {:?}", started.elapsed());

    // A nest that names no hook passes; one that runs the hook is refused by the hook wall.
    green_by_hook(&fx, &a, "Bash", &nest);
    let program = ["serve", "hook"].join(" ");
    let out = hook(&fx, &a, "Bash", &format!("{nest}; {program}"));
    let reason = block_reason(&out).unwrap_or_else(|| panic!("a nest that runs the hook must be refused\n{out}"));
    assert!(reason.contains("runs THOR's own hook program by hand"), "{reason}");
    green_by_hook(&fx, &a, "Bash", &format!("{nest}; {program} --no-record"));
}

/// A `cd` the shell refuses moves nothing, and a work tree names no
/// repository: every call here pushes alpha, so alpha's push ban refuses it, because none of them moves the call into beta. The same
/// folder named the way the shell takes it still moves the push into beta.
#[test]
fn a_cd_the_shell_refuses_or_a_work_tree_never_moves_a_command_out_of_the_session() {
    let fx = fixture(&[
        rule("alpha-no-push", &["git push"], Some("alpha"), forbidden(&["git push"])),
        rule("beta-no-force", &["git push"], Some("beta"), forbidden(&["--force"])),
    ]);
    let a = fx.alpha.clone();
    for cmd in [
        "cd ../beta extra; git push -q origin main",
        "cd -x ../beta; git push -q origin main",
        "cd -@ ../beta; git push -q origin main",
        "chdir ../beta; git push -q origin main",
        "sudo cd ../beta; git push -q origin main",
        "pushd ../beta extra; git push -q origin main",
        "git --work-tree=../beta push -q origin main",
        "GIT_WORK_TREE=../beta git push -q origin main",
        "git --git-dir=.git --work-tree=../beta push -q origin main",
    ] {
        red(&fx, &a, "Bash", cmd, "alpha-no-push", "git push");
    }
    for cmd in [
        "Set-Location ../beta extra; git push -q origin main",
        "Set-Location -x ../beta; git push -q origin main",
        "cd -Path ../beta extra; git push -q origin main",
    ] {
        red(&fx, &a, "PowerShell", cmd, "alpha-no-push", "git push");
    }
    for cmd in [
        "cd -P ../beta; git push -q origin main",
        "cd -- ../beta; git push -q origin main",
        "pushd ../beta; git push -q origin main",
        "git -C ../beta push -q origin main",
        "git --git-dir=../beta/.git --work-tree=. push -q origin main",
    ] {
        green(&fx, &a, "Bash", cmd);
    }
    for cmd in ["Set-Location -Path ../beta; git push -q origin main", "cd -ea Stop ../beta; git push -q origin main"] {
        green(&fx, &a, "PowerShell", cmd);
    }
}

/// Arithmetic hides no command from the hook: a `<<` in `((...))`, `$[...]` or
/// `for ((...))` is a shift, never a heredoc, a command inside arithmetic runs, and `$((cmd) )`
/// is a command substitution. None of the first three hides the next line.
#[test]
fn arithmetic_hides_no_command_from_the_hook() {
    let fx = fixture(&[rule("door-prod", &["docker exec"], None, forbidden(&["acme-prod node -e"]))]);
    let a = fx.alpha.clone();
    let bad = "docker exec acme-prod node -e 1";
    for cmd in [
        format!("(( x = 1 << 2 ))
{bad}"),
        format!("echo $[1<<2]
{bad}"),
        format!("for ((i=0; i<<1; i++)); do :; done
{bad}"),
        format!("(( $({bad}) ))"),
        format!("echo $(( $({bad}) + 1 ))"),
        format!("echo $(({bad}) )"),
    ] {
        red(&fx, &a, "Bash", &cmd, "door-prod", "acme-prod node -e");
    }
    green(&fx, &a, "Bash", &format!("(({bad}))"));
    green(&fx, &a, "Bash", "(( x = 1 << 2 ))
ls");
}
