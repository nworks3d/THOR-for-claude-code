/// The workflow starter pack: the coding-workflow habits that, in a store
/// built up over months of real use, were marked useful again and again (or
/// served often) and that hold for ANY developer on ANY project.
/// It exists so that someone who installs THOR with one sentence to their
/// agent starts with the working experience of the person who built it,
/// without having to learn it the same hard way.
///
/// WHAT IS IN HERE AND WHAT IS NOT. Everything below is generic: no names,
/// hosts, machines, clients, languages or paths of one owner. A habit that only holds for one person's setup (a preferred
/// reply length, a commit identity, a NAS, a "no AI attribution" policy) is
/// NOT here, and neither is a habit THOR already ships by another route (the
/// post-compaction reminder, the honesty notes in `working_contract`).
///
/// BINDINGS. Only two notes are pinned (`off-topic-work-gets-its-own-session` and
/// `files-go-in-the-folder-of-their-subject`, which have no tool or file to bind to): a pinned
/// note is read at every session start, and the session-start block is where THOR's token cost
/// lives. Every other note is bound to the moment or the command it is about (commit, push,
/// publish, delete, deploy, install), so it arrives right before the step it is about, once
/// per context.
///
/// HELPER-AGENT MODE IS NOT IN THE PACK. Its notes (`helper_mode_notes`) are seeded into a
/// new memory beside the pack, because a helper costs a fixed start-up context and the user
/// cannot steer it halfway. `install --set-helpers off` retracts them, with the three
/// helper notes of the starting set.
///
/// SEVERITY. None carries one, like the notes in `working_contract`. A note
/// called costly or irreversible with no check is listed by doctor as
/// toothless and is later asked about, one at a time, with the turn held: a
/// new user would meet that nag for rules they never chose. Without a weight
/// the four notes at one moment are equals, and all of them fit one block
/// (see `a_moments_starter_notes_fit_one_block`).
///
/// TEETH. Two notes carry a check, and only on a Windows install (the owner's
/// goal: an agent never flashes a console window, for any user):
/// `windowless-processes-on-windows` (`requires` on `Start-Process`, answered by
/// `-WindowStyle`, `-NoNewWindow`, `ms-settings:`, `windowsdefender:`,
/// `control.exe`, `.cpl`, `http://`, `https://` or `file:///`) and
/// `scheduled-task-not-interactive` (`forbidden` `/it` on `schtasks /create`).
/// Both checks are tried through the real guard when a note is stored. The match is on words,
/// so `/it` also refuses a forward-slash path segment `/it/`, and a `$p = Start-Process ...`
/// assignment is not seen by the guard at all (a miss, never a false block). Every other note
/// carries no check, because the candidate checks tried for them (a ban on --no-verify, "names a model", "says
/// subagent", "names a working folder or says read-only", "start a process hidden", a ban on
/// staging .env files, a force-push ban) each refused legitimate calls. A new user must never
/// get a false block from a note they did not write, so every one of these stays a note.
///
/// They are ordinary notes. Retract one, or rewrite it, and nothing else
/// notices.
pub fn workflow_starter_pack() -> Vec<model::item::Item> {
    workflow_starter_pack_for(cfg!(windows))
}

/// The starter pack for a platform: `windows` decides whether the two console-flash
/// notes carry their refusing check.
pub fn workflow_starter_pack_for(windows: bool) -> Vec<model::item::Item> {
    use intent::Action;
    use model::item::{Binding, Check, TargetKind};

    // The check rides only on a Windows install; elsewhere the note stays a note.
    let with_check = |mut item: model::item::Item, check: Check| {
        item.check = windows.then_some(check);
        item
    };

    let moment = |a: Action| Binding::Moment(a);
    let command = |c: &str| Binding::Target { kind: TargetKind::Command, value: c.to_string() };
    let note = starter_note;

    vec![
        // COMMIT (four), then PUSH (four): a place holds at most four notes
        // (`model::item::MAX_ITEMS`) and the gate refuses a fifth that could
        // never reach a block, so each moment is kept at four. The wording of
        // the "only when asked" note still covers committing: it is shown at
        // the push, and the agent's own defaults already ask before a commit.
        changelog_commit_note(),
        note(
            "run-the-tests-before-saying-done",
            "Solve a case completely, with a test that proves it; run the project's tests or build \
             before you say done or push, and quote the real result. Never --no-verify. No workaround, \
             no second path beside the existing one, no TODO or known limitation: if it cannot be done \
             cleanly, say so.",
            "A change pushed without a test or build run, or patched around a case it could not solve \
             cleanly, turns out to be as safe as one pushed after a run.",
            // The commit-time half of this note (run the tests or build first)
            // lives in `commit-hygiene`, so a commit holds three starter notes
            // with the changelog flow on, and a beginner's own rule still fits.
            vec![moment(Action::Push)],
        ),
        note(
            "never-commit-a-secret",
            "Never commit a secret: key, token, password or .env file. Real values live in a \
             gitignored file, with a tracked template such as .env.example beside it. Look at what is \
             staged before every commit. A secret that was committed must be rotated: history keeps it.",
            "A secret that reached a commit stays harmless once a later commit deletes the file.",
            vec![moment(Action::Commit), moment(Action::Credentials)],
        ),
        note(
            "commit-push-deploy-only-when-asked",
            "Commit, push, tag, release and deploy only when the user says so in this session; an \
             earlier yes does not carry over, and a brief that quotes one does not count. Never \
             force-push a shared branch such as main: rewriting history is for your own unpushed \
             branch, when asked.",
            "Committing or deploying on your own initiative turns out to be welcome as often as \
             waiting for the go.",
            vec![moment(Action::Push), moment(Action::Deploy)],
        ),
        note(
            "commit-hygiene",
            "Before a commit run the project's tests or build, quote the result, never --no-verify. \
             Comments say what and why in the present tense: no date, ticket or fix story (git holds \
             that). Message: one plain line; git commit -F for several. Stage only what you mean; keep \
             each file's line endings.",
            "A comment that tells the history of a fix, a long marketing-style message or a flipped \
             line ending is found as easy to read and review as a plain present-tense one.",
            vec![moment(Action::Commit)],
        ),
        note(
            "check-where-you-push-and-what-is-on-main",
            "Before a push, have an independent read-only review hunt slop (history comments, copied \
             helpers, dead code) and fix all it finds. Confirm folder, branch, remote and git fetch; \
             release state comes from git, never memory. Public repository: scan for secrets, \
             usernames, paths, hosts; zero hits.",
            "A push with no independent review, or a claim about the remote made from memory, turns \
             out as clean as one made after a review and a fetch.",
            vec![moment(Action::Push)],
        ),
        note(
            "scan-before-it-goes-public",
            "Before a push to a public repository, or before a repository is made public, scan the \
             tree for secrets, usernames, local paths, private hostnames and customer data, and \
             require zero hits on every push, not once. Public is irreversible: caches copy it in \
             minutes.",
            "A push to a public repository without a fresh scan turns out never to leak anything.",
            // The push half is carried by `check-where-you-push-and-what-is-on-main`,
            // so a push holds three starter notes and a publish holds this one.
            vec![moment(Action::Publish)],
        ),
        note(
            "rehearse-destructive-steps-on-a-copy",
            "Never delete or overwrite data you did not create unless asked. Rehearse a delete, a \
             migration or a deploy on a throwaway copy first, and never test a write path against \
             live data. After a slip, undo it in the same turn and measure that it is undone.",
            "A destructive step run first against live data turns out as safe as one rehearsed on a \
             copy.",
            vec![moment(Action::Delete), moment(Action::Deploy)],
        ),
        note(
            "search-the-signpost-before-writing-a-helper",
            "Each repo keeps a signpost file (ARCHITECTURE.md) listing its parts and shared helpers. \
             Search it and the code before writing a helper or adding a dependency: a second copy is a \
             defect. Every brief to a helper agent names the signpost and the helpers to reuse.",
            "A helper written without a look at the signpost turns out as free of copies as one \
             written after it.",
            vec![command("Agent"), moment(Action::Install)],
        ),
        note(
            "pin-a-dependency-with-its-reason",
            "Pin a dependency version only with a comment saying why, next to the pin, or someone \
             will 'improve' it back to latest. Add a dependency only when the standard library or \
             one already installed cannot do the job.",
            "A pin with no reason next to it is found to survive later cleanups as often as one that \
             has a reason.",
            vec![moment(Action::Install)],
        ),
        // Bound to the command they are about. A command place holds four
        // notes at most, so these stay two or one apiece and leave room for
        // the owner's own.
        note(
            "absolute-paths-not-the-shell-working-directory",
            "Do not trust the shell's working directory after a cd: it can stick into the next call \
             or reset to the repo root. Use absolute paths in every command and every agent brief, \
             and write back to the same absolute path you read from.",
            "A relative path used after a cd is found to land in the same folder every time, in the \
             shell and in agents.",
            vec![command("cd")],
        ),
        note(
            "script-file-not-shell-quoting",
            "Text with quotes, backticks, $ or backslashes goes into a script file written with the \
             Write tool, then run that file. A one-liner for bash, node or python, or a heredoc, \
             can silently mangle it. In PowerShell, feed the remote script to ssh via \
             stdin: nested double quotes get re-quoted.",
            "Nested quotes and backslashes pass intact through a shell one-liner or heredoc on this \
             machine.",
            vec![command("bash -c"), command("node -e"), command("python -c")],
        ),
        note(
            "keep-only-what-is-needed",
            "Rebuildable things (build output, caches, models, installers, scratch and worktree folders, db copies) stay out of a repo and a backup. Each session and helper works in its own folder, cleaned up when done. Junk goes, a new tool replaces the old; usable or doubtful files go only on the owner's yes.",
            "Build output, caches or database copies committed or backed up are found to cost nothing, and scratch left behind is found harmless.",
            vec![moment(Action::Delete), moment(Action::Install)],
        ),
        with_check(
            note(
                "windowless-processes-on-windows",
                "On Windows Start-Process must run hidden: add -WindowStyle Hidden or -NoNewWindow. If the user \
                 asked to see this window, use -WindowStyle Normal. Also fine: \
                 ms-settings:, windowsdefender:, control.exe, a .cpl file, http://, https:// or file:///. \
                 Python: CREATE_NO_WINDOW.",
                "A visible console window started by an agent is found to leave the user's focus alone.",
                vec![command("Start-Process")],
            ),
            Check::Requires {
                when: "Start-Process".to_string(),
                required: [
                    "-WindowStyle",
                    "-NoNewWindow",
                    "ms-settings:",
                    "windowsdefender:",
                    "control.exe",
                    ".cpl",
                    "http://",
                    "https://",
                    "file:///",
                ]
                .map(String::from)
                .to_vec(),
                exempt: Vec::new(),
            },
        ),
        with_check(
            note(
                "scheduled-task-not-interactive",
                "Never create a scheduled task with schtasks /create and /it or /IT: an interactive task opens a \
                 console window at every run and steals focus. Leave it out, or let the task start a \
                 hidden launcher (wscript.exe, or powershell -WindowStyle Hidden).",
                "An interactive scheduled task (/it) is found to run without any console window.",
                vec![command("schtasks /create")],
            ),
            Check::Forbidden { literals: vec!["/it".to_string(), "/IT".to_string()] },
        ),
        // A subject that does not belong to this session gets its own session,
        // prepared by the assistant so the person only clicks. An orientation,
        // pinned: it has no tool or file to bind to, it is read at session start.
        model::item::Item {
            kind: model::item::Kind::Orientation,
            ..note(
                OFF_TOPIC_NOTE_ID,
                OFF_TOPIC_NOTE_TEXT,
                "A person starts on an unrelated subject in this session and the assistant never offers a session of its own for it.",
                vec![Binding::Always],
            )
        },
        // Where new files go. Pinned like the note above: no tool or file to
        // bind to, it matters whenever a file is about to be written.
        model::item::Item {
            kind: model::item::Kind::Orientation,
            ..note(
                FILES_IN_SUBJECT_FOLDER_NOTE_ID,
                FILES_IN_SUBJECT_FOLDER_NOTE_TEXT,
                "Files the assistant writes loose into the home, Desktop, Downloads or Documents folder are found just as easy to find again as files in a folder of their subject.",
                vec![Binding::Always],
            )
        },
    ]
}

/// The id of the starter note that keeps new files out of the broad places.
pub const FILES_IN_SUBJECT_FOLDER_NOTE_ID: &str = "files-go-in-the-folder-of-their-subject";

/// Its text (under 300 characters, a test holds that).
pub const FILES_IN_SUBJECT_FOLDER_NOTE_TEXT: &str = "New files for the person go in the folder of the subject being worked on, never loose in the home folder, Desktop, Downloads or Documents itself. A new subject gets its own folder first (install --topic from inside it), then the files.";

/// The id of the starter note that makes off-topic work get its own session.
pub const OFF_TOPIC_NOTE_ID: &str = "off-topic-work-gets-its-own-session";

/// Its text: short on purpose (the tools that do it are named in the first-session
/// text, `questionnaire::ASSISTANT_RULES`).
pub const OFF_TOPIC_NOTE_TEXT: &str = "A topic that does not fit this conversation's work or folder: say so in one sentence, offer its own conversation. On yes: make a folder in their Documents folder (real local name), run install --topic there, move and rename this one if it has no work yet, else prepare a new one. They type nothing.";

/// One starter note, as every note of the pack and of helper-agent mode is
/// built: a global rule with the `workflow-starter` tag, no severity, no check.
pub(crate) fn starter_note(id: &str, text: &str, falsifier: &str, bindings: Vec<model::item::Binding>) -> model::item::Item {
    model::item::Item {
        id: id.to_string(),
        kind: model::item::Kind::Rule,
        text: text.to_string(),
        bindings,
        severity: None,
        project: None,
        tags: vec!["workflow-starter".to_string()],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: None,
    }
}

/// The text the commit note carried before the changelog flow was asked per
/// project. `set_changelog_flow` rewrites a stored note only when it still
/// reads exactly like this: a note the owner changed is left alone.
pub(crate) const OLD_CHANGELOG_COMMIT_TEXT: &str = "If the project keeps a CHANGELOG, add a line for every user-visible change in the same commit, and bump the version when releases are versioned. Create a changelog only if the owner said yes to first-session item 12; else keep what exists. Re-read the README for claims made untrue.";

/// A flow note: a starter note that also carries the `changelog-flow` tag, so
/// the notes of the flow can be told apart (and hidden in a project that said
/// no, see `serve::changelog_flow`).
pub(crate) fn flow_note(id: &str, text: &str, falsifier: &str, bindings: Vec<model::item::Binding>) -> model::item::Item {
    let mut item = starter_note(id, text, falsifier, bindings);
    item.tags.push(serve::changelog_flow::TAG.to_string());
    item
}

/// The commit note of the changelog flow (point 1 of the flow, and what a
/// project with no changelog or version yet does). It keeps the id the starter
/// pack always had, so a store that holds the old text can be refreshed.
pub fn changelog_commit_note() -> model::item::Item {
    flow_note(
        "changelog-with-every-user-visible-change",
        "If the owner said yes to a changelog here, or the project keeps one: add a line for every change a user can see, in the same commit. No CHANGELOG.md yet: create it ('# Changelog', an 'Unreleased' section, nothing invented). No version yet: propose 0.1.0. Re-read the README for claims made untrue.",
        "A user-visible change lands with no changelog line in a project that keeps one, and the next release notes still come out complete.",
        vec![model::item::Binding::Moment(intent::Action::Commit)],
    )
}

/// The three release notes of the changelog flow: what a release opens with,
/// how versions move, and where the current version is read from. They are
/// bound to the moments a release is made (`gh release create` is a publish)
/// and to `git tag`, never pinned, never with a check: a place holds four
/// notes at most and the commit and push moments are full, so they wait for
/// the release itself. A tag or release only on the person's ask is the
/// existing note `commit-push-deploy-only-when-asked`. Seeded in a new memory;
/// `install --set-changelog-flow on` stores them in an older one.
pub fn changelog_flow_notes() -> Vec<model::item::Item> {
    use model::item::{Binding, TargetKind};
    // The commands a release is made with, not the Publish moment: the
    // scan-before-public note holds that place, so a publish never carries more
    // than three starter notes with the flow on.
    let release = || {
        vec![
            Binding::Target { kind: TargetKind::Command, value: "gh release create".to_string() },
            Binding::Target { kind: TargetKind::Command, value: "git tag".to_string() },
        ]
    };
    vec![
        flow_note(
            "changelog-flow-release-opens-with-what-changed",
            "A release opens with what changed: the changelog gets a section for the new version BEFORE the version number goes up. Plain words for a user, what changed for them. Short. No internal ids, test counts or mechanism detail.",
            "A release made with no changelog section written first is found just as easy to follow for a user.",
            release(),
        ),
        flow_note(
            "changelog-flow-versions-move-in-small-steps",
            "Versions move in small steps: a round of work is one step in the last digit. The middle or first digit moves only on the person's own word. A new project with no version number starts at 0.1.0.",
            "Jumping the middle or first digit on your own initiative is found as welcome as waiting for the person's word.",
            release(),
        ),
        flow_note(
            "changelog-flow-read-the-version-from-git",
            "Before you name or raise a version number, look at what git really holds: fetch, then read the current version from the main branch, never from memory. Tag or release only when the person asks, each time.",
            "A version number named from memory turns out right as often as one read from the main branch after a fetch.",
            release(),
        ),
    ]
}
