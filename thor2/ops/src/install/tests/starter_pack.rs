use super::*;

/// Why: a starter pack that is stored and then
/// never speaks (bound to a moment nothing produces), or that carries the
/// owner's own life into someone else's memory. A friend who installs
/// THOR on one sentence gets exactly this set; it has to fire where it
/// says and say nothing that is only true for the person who wrote it.
#[test]
fn the_workflow_starter_pack_is_generic_bound_and_within_the_limit() {
    let pack = workflow_starter_pack();
    assert!(pack.len() >= 12, "the starter pack shrank to {} notes", pack.len());
    let mut ids = std::collections::HashSet::new();
    let mut pinned = 0;
    for item in &pack {
        assert!(ids.insert(item.id.clone()), "{} is in the pack twice", item.id);
        // The one pinned orientation of the pack (off-topic work gets its own
        // session) is read at session start; every other note is a rule.
        let off_topic = item.id == OFF_TOPIC_NOTE_ID || item.id == FILES_IN_SUBJECT_FOLDER_NOTE_ID;
        let kind = if off_topic { model::item::Kind::Orientation } else { model::item::Kind::Rule };
        assert_eq!(item.kind, kind, "{}", item.id);
        assert!(item.project.is_none(), "{} is scoped to a project, a new user has none", item.id);
        let mut tags = vec!["workflow-starter".to_string()];
        if serve::changelog_flow::is_flow_note(&item.id) {
            tags.push(serve::changelog_flow::TAG.to_string());
        }
        assert_eq!(item.tags, tags, "{}", item.id);
        assert!(item.falsifier.is_some(), "{} names nothing that would prove it wrong", item.id);
        assert!(
            item.text.chars().count() <= 300,
            "{} is {} characters, over the limit the gate enforces",
            item.id,
            item.text.chars().count()
        );
        assert!(item.text.is_ascii(), "{} holds a non-ASCII character", item.id);
        assert!(!item.bindings.is_empty(), "{} fires nowhere", item.id);
        for b in &item.bindings {
            if let model::item::Binding::Moment(a) = b {
                assert!(!model::gate::is_dead_moment(*a), "{} binds to {a:?}, which nothing produces", item.id);
            }
        }
        if item.bindings.contains(&model::item::Binding::Always) {
            pinned += 1;
        }
        let lowered = format!("{} {}", item.text, item.falsifier.as_deref().unwrap_or("")).to_lowercase();
        for personal in [
            "c:\\users", "/home/", "10.0.", "@", "www.", "nas ", "printer", "klipper", "filament", "dutch",
        ] {
            assert!(!lowered.contains(personal), "{} mentions '{personal}', which is not generic", item.id);
        }
    }
    assert!(pinned <= 3, "{pinned} starter notes are pinned: every one of them is read at every session start");
}

/// The efficiency rules (a main session at $166 and
/// its helpers at $492: 65k of start context per helper, bundled tasks of
/// 150 to 350 steps, repeated full suites, polling, re-read reports) live in
/// the two notes bound to the Agent tool, with no model names (they go
/// stale) and each under the 300 characters the gate allows.
#[test]
fn the_helper_notes_state_the_efficiency_rules_without_model_names() {
    let pack = helper_mode_notes();
    let note = |id: &str| pack.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("{id} left helper mode")).text.to_lowercase();
    let orchestrator = note("orchestrator-mode-saves-quota");
    let brief = note("an-agent-brief-stands-alone");
    for (text, must) in [
        (&orchestrator, "one per task"),
        (&orchestrator, "never a bundle"),
        (&orchestrator, "not for: questions, jobs of seconds, work needing this chat or quick back-and-forth, checking helper results"),
        (&orchestrator, "chat stays free"),
        (&orchestrator, "targeted tests, one full run last"),
        (&orchestrator, "release: one push, tested, nothing after"),
        (&brief, "check every 20-30 min, 3 times"),
        (&brief, "judge dead by last activity"),
        (&brief, "summary (not a read-first list)"),
        (&brief, "same subject later: same helper, new full brief"),
        (&brief, "long job: it runs it, time limit, log, no stopping"),
    ] {
        assert!(text.contains(must), "the helper notes lost '{must}': {text}");
    }
    for text in [&orchestrator, &brief] {
        assert!(text.chars().count() <= 300, "{} characters: {text}", text.chars().count());
        for model_name in ["opus", "sonnet", "haiku", "gpt", "claude", "fable"] {
            assert!(!text.contains(model_name), "a model name goes stale: {model_name} in {text}");
        }
    }
}

/// Helper-agent mode is ON in a new memory (owner it
/// had been off): its two notes are seeded into a NEW
/// store beside the pack, never in the pack itself, and they are as
/// generic and as small as every other starter note.
#[test]
fn the_helper_notes_are_outside_every_seeded_set_and_as_clean_as_the_pack() {
    let helpers = helper_mode_notes();
    let ids: Vec<&str> = helpers.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, crate::questionnaire::HELPER_MODE_NOTES);
    for seeded in working_contract().into_iter().chain(workflow_starter_pack()) {
        assert!(!ids.contains(&seeded.id.as_str()), "{} is in the pack itself", seeded.id);
    }
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_store(&db).unwrap();
    let seeded = seed_working_contract(&db).unwrap();
    for id in &ids {
        assert!(seeded.iter().any(|s| s.id == *id && s.stored), "{id} is not seeded into a new memory");
    }
    for item in &helpers {
        assert_eq!(item.kind, model::item::Kind::Rule);
        assert_eq!(item.tags, vec!["workflow-starter".to_string()]);
        assert!(item.project.is_none() && item.check.is_none() && item.severity.is_none());
        assert!(item.falsifier.is_some() && item.text.is_ascii() && item.text.chars().count() <= 300, "{}", item.id);
    }
}

/// A changelog and version rule depends on the project's own convention:
/// it has to say "if the project keeps one", and it may never refuse
/// anything, because a project without a changelog would be blocked on a
/// file it never had.
#[test]
fn the_changelog_note_is_adaptive_and_has_no_tooth() {
    let note = workflow_starter_pack()
        .into_iter()
        .find(|i| i.id == "changelog-with-every-user-visible-change")
        .expect("the changelog note is part of the starter pack");
    assert!(note.text.to_lowercase().contains("or the project keeps one"), "{}", note.text);
    assert!(note.check.is_none(), "a project convention is never a refusal");
    assert!(note.bindings.contains(&model::item::Binding::Moment(intent::Action::Commit)));
}

/// Found in three real evaluation reports: the refusal
/// of a visible `Start-Process` carries the note's text, so that text must
/// say in one plain sentence what to do for a window the user asked for.
#[test]
fn the_windowless_note_says_in_one_sentence_how_to_open_a_window_the_user_asked_for() {
    let pack = workflow_starter_pack();
    let note = pack.iter().find(|i| i.id == "windowless-processes-on-windows").unwrap();
    assert!(note.text.contains("If the user asked to see this window, use -WindowStyle Normal."), "{}", note.text);
    assert!(note.text.chars().count() <= 300, "{} characters", note.text.chars().count());
}

/// Found in a real evaluation report: PowerShell 5.1 re-quotes escaped double
/// quotes inside an ssh argument and it cost three tries. The note about
/// script files says to feed the remote script to ssh on stdin, and
/// informs only. Its places are unchanged: a command place holds four
/// notes at most, and `ssh` is a place the owner's own notes use.
#[test]
fn the_quoting_note_names_the_powershell_ssh_trap_and_stays_a_note() {
    let pack = workflow_starter_pack();
    let note = pack.iter().find(|i| i.id == "script-file-not-shell-quoting").unwrap();
    assert!(note.text.contains("In PowerShell, feed the remote script to ssh via stdin"), "{}", note.text);
    assert!(note.text.chars().count() <= 300, "{} characters", note.text.chars().count());
    assert!(note.check.is_none(), "inform only");
    assert_eq!(note.bindings.len(), 3, "bash -c, node -e and python -c");
}

/// Only a check proven against real calls may ride in the pack, and the
/// replay (see `workflow_starter_pack`'s TEETH paragraph) found none that
/// never refuses a legitimate call. Adding one means replaying it over the
/// recorded corpus first and listing it here by id.
#[test]
fn only_audited_starter_notes_carry_a_check() {
    let audited: &[&str] = &["windowless-processes-on-windows", "scheduled-task-not-interactive"];
    for item in workflow_starter_pack() {
        if item.check.is_some() {
            assert!(audited.contains(&item.id.as_str()), "{} carries a check nobody replayed", item.id);
        }
    }
}

/// "Geen pop cmd": on Windows an agent must never flash a console window,
/// for any user. A new memory gets two starter rules that REFUSE, and
/// only on a Windows install: a `Start-Process` with no hidden form and
/// no target the user asked to see, and an interactive `schtasks /create`.
/// Every call the user wanted visible, and every harmless one, passes.
#[cfg(windows)]
#[test]
fn a_windows_install_refuses_a_console_flash_and_lets_the_wanted_calls_through() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_and_seed_store(&db).unwrap();
    let store = EventStore::open_read_only(&db).unwrap();
    let cwd = dir.path();
    let owner_said_nothing: &dyn Fn() -> Result<Vec<String>, String> = &|| Ok(Vec::new());
    let verdict = |tool: &str, command: &str| {
        let input = serde_json::json!({ "command": command });
        serve::guard_verdict::pre_tool(&store, tool, Some(&input), None, Some(cwd), Some(cwd), Some(owner_said_nothing))
            .verdict
            .map(|v| v.rule_id.unwrap_or_default())
    };
    for refused in [
        "Start-Process cmd.exe -ArgumentList '/c x'",
        "Start-Process -FilePath python -ArgumentList 'job.py'",
        "Start-Process notepad.exe",
    ] {
        assert_eq!(verdict("PowerShell", refused).as_deref(), Some("windowless-processes-on-windows"), "{refused}");
    }
    assert_eq!(
        verdict("Bash", "powershell -Command \"Start-Process cmd.exe -ArgumentList '/c x'\"").as_deref(),
        Some("windowless-processes-on-windows"),
        "the same call through the Bash tool"
    );
    for passes in [
        "Start-Process cmd.exe -ArgumentList '/c x' -WindowStyle Hidden",
        "Start-Process cmd.exe -ArgumentList '/c x' -NoNewWindow -Wait",
        "Start-Process ms-settings:windowsdefender",
        "Start-Process windowsdefender:",
        "Start-Process control.exe mmsys.cpl",
        "Start-Process https://example.com/docs",
        "Start-Process http://localhost:3000",
        "Start-Process msedge \"file:///C:/work/demo.html\"",
        "Start-Process cmd.exe -ArgumentList '/c x' -WhatIf",
        "Get-Process | Where-Object Name -eq cmd",
    ] {
        assert_eq!(verdict("PowerShell", passes), None, "{passes}");
    }
    let task = "schtasks /create /tn x /tr \"wscript.exe C:\\x.vbs\" /sc once /st 23:59";
    assert_eq!(
        verdict("PowerShell", &format!("{task} /it /ru me /f")).as_deref(),
        Some("scheduled-task-not-interactive"),
        "an interactive task flashes a window"
    );
    for refused in [format!("{task} /IT"), format!("{task} /it"), "schtasks.exe /create /tn x /tr y /sc daily /it".to_string()] {
        assert_eq!(verdict("PowerShell", &refused).as_deref(), Some("scheduled-task-not-interactive"), "{refused}");
    }
    for passes in [task, "schtasks /query /tn x /v /fo LIST", "schtasks /run /tn x", "schtasks /create /tn x /tr \"C:\\it\\run.vbs\" /sc daily"] {
        assert_eq!(verdict("PowerShell", passes), None, "{passes}");
    }
}

/// Off Windows the same two notes stay, as plain notes: nothing there
/// can flash a console window, and a rule that can refuse must never
/// ride into an install it does not describe.
#[test]
fn off_windows_the_console_flash_notes_carry_no_check() {
    for id in ["windowless-processes-on-windows", "scheduled-task-not-interactive"] {
        let on = workflow_starter_pack_for(true);
        let off = workflow_starter_pack_for(false);
        let on = on.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("{id} left the pack"));
        let off = off.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("{id} left the off-Windows pack"));
        assert!(on.check.is_some(), "{id} lost its check on Windows");
        assert!(off.check.is_none(), "{id} refuses on a platform with no console window to flash");
        assert_eq!(on.text, off.text, "{id}: the note says the same on every platform");
    }
}

/// Helper-agent mode is switched off by retracting its two notes. They
/// carry no check, so the retract guard for a biting check (N4) never
/// stands in the way, and `install --set-helpers off` still works.
#[test]
fn set_helpers_off_still_retracts_its_notes_because_they_carry_no_check() {
    assert!(helper_mode_notes().iter().all(|n| n.check.is_none()), "a helper note must never carry a check");
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    EventStore::new(&db).unwrap();
    let on = set_helpers(&db, true).unwrap();
    assert!(on.iter().all(|(_, change)| matches!(change, HelperChange::Stored)), "{on:?}");
    let off = set_helpers(&db, false).unwrap();
    // Every note about helper assistants: the two of helper-agent mode and three of the starting set.
    assert_eq!(off.len(), 5);
    assert!(off.iter().all(|(_, change)| matches!(change, HelperChange::Retracted)), "{off:?}");
}

/// `install --set-starter-rules off` retracts the work-habit notes and
/// only those: the notes THOR needs, the helper notes, the changelog notes
/// and the two notes that offer a folder for a subject all stay. `on`
/// stores them again and a second run of either changes nothing.
#[test]
fn set_starter_rules_switches_the_work_habits_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_and_seed_store(&db).unwrap();
    let live = |id: &str| model::store::show(&EventStore::open_read_only(&db).unwrap(), id).is_ok();
    let habits = starter_rule_notes();
    assert!(habits.len() >= 20, "about twenty notes are switched: {}", habits.len());
    assert!(habits.iter().all(|n| live(&n.id)), "all of them are live in a new memory");

    let off = set_starter_rules(&db, false).unwrap();
    assert_eq!(off.len(), habits.len());
    assert!(off.iter().all(|(_, c)| matches!(c, HelperChange::Retracted)), "{off:?}");
    assert!(habits.iter().all(|n| !live(&n.id)));
    // What stays.
    let kept: Vec<String> = working_contract()
        .into_iter()
        .map(|n| n.id)
        .filter(|id| !STARTER_HABIT_CONTRACT_NOTES.contains(&id.as_str()) && !crate::questionnaire::HELPER_CONTRACT_NOTES.contains(&id.as_str()))
        .chain(helper_mode_notes().into_iter().map(|n| n.id))
        .chain(crate::questionnaire::HELPER_CONTRACT_NOTES.iter().map(|s| s.to_string()))
        .chain(changelog_flow_notes().into_iter().map(|n| n.id))
        .chain([OFF_TOPIC_NOTE_ID.to_string(), FILES_IN_SUBJECT_FOLDER_NOTE_ID.to_string(), changelog_commit_note().id])
        .collect();
    for id in &kept {
        assert!(live(id), "{id} is not a work habit and stays");
    }
    for id in ["anchor-what-the-fact-is-about", "words-inform-a-proof-forbids", model::store::SETUP_NOTE_ID] {
        assert!(live(id), "{id} is something THOR needs and stays");
    }

    // A second run changes nothing.
    let again = set_starter_rules(&db, false).unwrap();
    assert!(again.iter().all(|(_, c)| matches!(c, HelperChange::AlreadyOff)), "{again:?}");
    // On stores them again, once.
    let on = set_starter_rules(&db, true).unwrap();
    assert!(on.iter().all(|(_, c)| matches!(c, HelperChange::Restored)), "{on:?}");
    assert!(habits.iter().all(|n| live(&n.id)));
    let twice = set_starter_rules(&db, true).unwrap();
    assert!(twice.iter().all(|(_, c)| matches!(c, HelperChange::AlreadyOn)), "{twice:?}");
}

/// A starter note that carries a refusing check is removed in two steps,
/// the way the first-session catalogue and AGENTS.md say: clear its check
/// with a revise that says why, then retract it. Before THOR has tried the
/// check (a fresh install) the retract goes through as before; once it
/// bites, the retract guard (N4) asks for the clearing first.
#[test]
fn a_windows_starter_note_is_removed_by_clearing_its_check_then_retracting() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = EventStore::new(&dir.path().join("thor.db")).unwrap();
    let pack = workflow_starter_pack_for(true);
    for id in ["windowless-processes-on-windows", "scheduled-task-not-interactive"] {
        let note = pack.iter().find(|n| n.id == id).unwrap();
        assert!(note.check.is_some(), "{id} carries a refusing check on Windows");
        model::store::declare(&mut store, "install", "install", installer(), note).unwrap();
        let mut cleared = note.clone();
        cleared.check = None;
        let baseline = model::gate::ClearedFields { check: true, ..Default::default() }.baseline(note);
        model::store::revise_because(&mut store, "s", "l", "mcp", &baseline, &cleared, note, Some("the owner does not want this note"))
            .unwrap_or_else(|e| panic!("{id}: clearing the check: {e}"));
        assert!(model::store::show(&store, id).unwrap().check.is_none());
        model::store::retract(&mut store, "s", "l", "mcp", id, "the owner does not want the note named windowless-processes in his setup", None)
            .unwrap_or_else(|e| panic!("{id}: retract after clearing: {e}"));
        assert!(model::store::show(&store, id).is_err(), "{id} is retracted");
    }
}

/// A block shows at most four notes (`model::item::MAX_ITEMS`) and a
/// command place holds at most four, so the pack must not crowd one
/// moment or command past what a block can carry in one showing, and must
/// leave the owner's own notes room on every command it binds.
#[test]
fn the_starter_pack_does_not_crowd_a_place() {
    use std::collections::HashMap;
    let mut per_place: HashMap<String, usize> = HashMap::new();
    // The pack and the changelog flow together (a project that said yes):
    // no place holds more than three starter notes, so the owner's own
    // first rule on a commit, a push or a publish always fits in the block.
    let flow: Vec<_> = changelog_flow_notes().into_iter().filter(|n| n.id != changelog_commit_note().id).collect();
    for item in workflow_starter_pack().into_iter().chain(flow) {
        for b in &item.bindings {
            *per_place.entry(format!("{b:?}")).or_default() += 1;
        }
    }
    for (place, n) in &per_place {
        let cap = if place.starts_with("Target") && !place.contains("git tag") && !place.contains("gh release create") { 2 } else { 3 };
        assert!(*n <= cap, "{place} holds {n} starter notes, over {cap}");
    }
}

/// What one moment shows is capped at four notes AND 1200 characters
/// (`serve::render::cap`): the starter notes at one moment have to fit
/// together, or the last one waits for a later showing and may never
/// come. No starter note carries a weight either, so none can crowd out
/// the owner's own heavier ones, and doctor has nothing to call toothless.
#[test]
fn a_moments_starter_notes_fit_one_block() {
    use std::collections::HashMap;
    let mut per_moment: HashMap<String, usize> = HashMap::new();
    for item in workflow_starter_pack() {
        assert!(item.severity.is_none(), "{} carries a weight, so doctor calls it toothless", item.id);
        for b in &item.bindings {
            if let model::item::Binding::Moment(a) = b {
                *per_moment.entry(format!("{a:?}")).or_default() += item.text.chars().count();
            }
        }
    }
    for (moment, chars) in &per_moment {
        assert!(*chars <= serve::render::MAX_BLOCK_CHARS, "{moment}: {chars} characters, over one block");
    }
}

/// Every starter note is accepted by the gate into a store that already
/// holds the working contract, and is then served at the place it names:
/// a rule bound to a moment nothing fires there would be stored and mute.
#[test]
fn a_starter_note_is_served_at_its_own_moment() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("thor.db");
    ensure_and_seed_store(&db).unwrap();
    let store = EventStore::open_read_only(&db).unwrap();
    let live = serve::live::live_items(&store).unwrap();
    for item in workflow_starter_pack() {
        if item.id == OFF_TOPIC_NOTE_ID || item.id == FILES_IN_SUBJECT_FOLDER_NOTE_ID {
            assert_eq!(item.bindings, vec![model::item::Binding::Always], "the off-topic note is pinned, served at session start");
            continue;
        }
        let mut input = serve::input::ServeInput::default();
        for b in &item.bindings {
            match b {
                model::item::Binding::Moment(a) => input.add_moment(*a),
                model::item::Binding::Target { kind: model::item::TargetKind::Command, value } => {
                    input.add_command(value)
                }
                _ => {}
            }
        }
        let ranked = serve::rank::select(&live, &input);
        assert!(ranked.iter().any(|r| r.id == item.id), "{} is not served at the place it names", item.id);
    }
}

/// The "no slop" method reaches a new memory: comments without history, a
/// complete solution with a test, the signpost before a helper, and an
/// independent review before a push. Each point lives in a note bound to
/// the step it is about, and `install --set-starter-rules off` takes it away
/// with the other work habits.
#[test]
fn the_no_slop_method_is_in_the_pack_at_the_steps_it_is_about() {
    let pack = workflow_starter_pack();
    let text = |id: &str| pack.iter().find(|n| n.id == id).unwrap_or_else(|| panic!("{id} left the pack")).text.to_lowercase();
    assert!(text("commit-hygiene").contains("comments say what and why"));
    assert!(text("run-the-tests-before-saying-done").contains("test that proves it"));
    assert!(text("run-the-tests-before-saying-done").contains("no workaround"));
    assert!(text("check-where-you-push-and-what-is-on-main").contains("independent read-only review"));
    let signpost = pack.iter().find(|n| n.id == "search-the-signpost-before-writing-a-helper").expect("the signpost note is in the pack");
    assert!(signpost.text.contains("ARCHITECTURE.md") && signpost.text.contains("brief"));
    assert!(signpost.bindings.contains(&model::item::Binding::Target { kind: model::item::TargetKind::Command, value: "Agent".into() }));
    assert!(starter_rule_notes().iter().any(|n| n.id == signpost.id), "--set-starter-rules switches the signpost note");
    // With helper-agent mode on, the Agent place holds its two notes plus this one:
    // one slot stays free for the owner's own note.
    let agent = |n: &model::item::Item| n.bindings.iter().any(|b| matches!(b, model::item::Binding::Target { value, .. } if value == "Agent"));
    let at_agent = pack.iter().filter(|n| agent(n)).count() + helper_mode_notes().iter().filter(|n| agent(n)).count();
    assert!(at_agent <= 3, "{at_agent} starter notes at the Agent call");
}
