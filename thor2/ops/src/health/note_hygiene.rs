use super::*;

/// How many live items are bound ONLY to a moment nothing in `serve` ever
/// fires - the shape the write gate (`model::gate::declare`) refuses to ADD,
/// but a real store can still hold: the gate protects only NEW writes, and
/// says nothing about what is already on disk.
///
/// Why this line exists: the gate refuses a new item bound only to `Answer`/`ClaimDone`
/// (`intent::from_draft`'s two products, which nothing in `serve` outside its tests fires), but
/// an item that already is bound that way fires exactly as silently. This line turns that
/// silence into a worklist: the owner decides what each one should re-bind to (a judgement
/// this report cannot supply), and cannot be unaware that they exist.
pub fn dead_moment_bindings_line(db: &Path) -> String {
    const NAMED_AT_MOST: usize = 10;
    let Ok(store) = open_store(db) else {
        return "dead moments: store unreadable, not checked".to_string();
    };
    let live = match live_items_of(&store, db) {
        Ok(live) => live,
        Err(why) => return not_checked("dead moments", &why),
    };
    let fireable = || live.iter().filter(|li| li.item.kind.can_fire());
    let dead: Vec<&str> = fireable()
        .filter(|li| !li.item.bindings.is_empty())
        .filter(|li| {
            li.item.bindings.iter().all(|b| {
                matches!(b, model::item::Binding::Moment(action) if model::gate::is_dead_moment(*action))
            })
        })
        .map(|li| li.id.as_str())
        .collect();
    // The two other ways a live item can never fire at a tool call. The write
    // gate refuses both for a NEW write (grounds 1 and 26) and counts nothing
    // already stored, so they are counted here, never hidden behind "none".
    let unbound: Vec<&str> = fireable().filter(|li| model::gate::is_unbound(&li.item)).map(|li| li.id.as_str()).collect();
    let project_only: Vec<&str> =
        fireable().filter(|li| model::gate::is_weighted_project_only(&li.item)).map(|li| li.id.as_str()).collect();
    if dead.is_empty() && unbound.is_empty() && project_only.is_empty() {
        return "dead moments: none - every live item's bindings can actually fire".to_string();
    }
    let sections: [(&str, &str, &str, &Vec<&str>); 3] = [
        (
            "dead moments",
            "dead moment",
            "bound ONLY to a moment nothing in serve ever fires (answer/claim_done) - re-bind each one with revise, \
             to Always, a command or a file",
            &dead,
        ),
        (
            "no binding",
            "no binding",
            "with NO binding at all, so they can never fire - bind each one with revise, to Always, a command, a file \
             or a moment, or retract it",
            &unbound,
        ),
        (
            "project-only",
            "project-only",
            "costly or irreversible and bound ONLY to a project name, which reaches a prompt where the owner types \
             that name and never a tool call - bind each one with revise to the file or command it is about, or set \
             severity house_style if the typed name is enough",
            &project_only,
        ),
    ];
    let mut out = Vec::new();
    for (heading, each, what, ids) in sections {
        if ids.is_empty() {
            continue;
        }
        let mut section = format!("{heading}: {} live item(s) {what}", ids.len());
        for id in ids.iter().take(NAMED_AT_MOST) {
            section.push_str(&format!("\n  {each}: {id}"));
        }
        if ids.len() > NAMED_AT_MOST {
            section.push_str(&format!("\n  {each}: and {} more, not named here", ids.len() - NAMED_AT_MOST));
        }
        out.push(section);
    }
    out.join("\n")
}

/// Doctor's `secrets in notes` line: how many live notes already carry a real
/// secret token in their text or falsifier, found with the SAME function the
/// write gate refuses with (`model::secrets`). Silent at zero.
///
/// It says plainly what cannot be done: the log is append-only, a retract
/// keeps history, and the backup is that log pushed to a remote, so a token
/// that is already in cannot be cleaned out, only rotated. It names the note
/// ids and the shape, never a value.
pub fn secrets_in_notes_line(db: &Path) -> Option<String> {
    const NAMED_AT_MOST: usize = 10;
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("secrets in notes", &why)),
    };
    let mut hits: Vec<(String, &'static str)> = Vec::new();
    let live = match live_items_of(&store, db) {
        Ok(live) => live,
        Err(why) => return Some(not_checked("secrets in notes", &why)),
    };
    for li in live.iter() {
        let falsifier = li.item.falsifier.as_deref().unwrap_or("");
        for found in model::secrets::find(&li.item.text).into_iter().chain(model::secrets::find(falsifier)) {
            hits.push((li.id.clone(), found.shape));
        }
    }
    if hits.is_empty() {
        return None;
    }
    let notes: std::collections::BTreeSet<&str> = hits.iter().map(|(id, _)| id.as_str()).collect();
    let mut out = format!(
        "secrets in notes: {} live note(s) carry what looks like a real secret token - the log is append-only and its \
         backup copies it, so history cannot be cleaned: ROTATE each one, then revise the note to say where the secret \
         lives (a file or variable name) instead of its value",
        notes.len()
    );
    for (id, shape) in hits.iter().take(NAMED_AT_MOST) {
        out.push_str(&format!("\n  secret: {id} ({shape})"));
    }
    if hits.len() > NAMED_AT_MOST {
        out.push_str(&format!("\n  secret: and {} more, not named here", hits.len() - NAMED_AT_MOST));
    }
    Some(out)
}

/// Doctor's `command anchors never fired` line: the live rules and
/// orientations whose command anchors have ALL never fired, on a real call or on
/// the owner's own prompt, and that no call can reach (`serve::dead_anchor`: a
/// short tool name, a fragment without its program, a stored sentence, a
/// program that is gone). Never called dead: a keyword anchor still fires when
/// the owner types it. Each is named with its anchor and the reason class; the
/// ones with no other binding left are named first.
///
/// WHAT IT STANDS ON, said in the line itself: this shell's `PATH`, THOR's own
/// `bin` folder and the real calls in the log. A command that lives only on
/// another machine is never called a non-program when some real call ran it,
/// and when none did it is only called never reached.
pub fn command_anchors_never_fired_line(db: &Path, full: bool) -> String {
    let Ok(store) = open_store(db) else {
        return "command anchors never fired: store unreadable, not checked".to_string();
    };
    let events = match all_events(&store, db) {
        Ok(events) => events,
        Err(why) => return not_checked("command anchors never fired", &why),
    };
    let corpus = serve::legit::Corpus::load_from(&events, &store);
    let judge = serve::dead_anchor::Judge::new(&corpus, &mcp::served_tool_names(), &serve::dead_anchor::own_dirs(Some(db)));
    let mut verdicts: std::collections::HashMap<String, Option<serve::dead_anchor::Reason>> = Default::default();
    let mut with_anchors = 0usize;
    // (fires nowhere, id, project, what, class)
    let mut dead: Vec<(bool, Rot, &'static str)> = Vec::new();
    let live = match live_items_of(&store, db) {
        Ok(live) => live,
        Err(why) => return not_checked("command anchors never fired", &why),
    };
    for li in live.iter().filter(|li| li.item.kind.can_fire()) {
        let anchors = serve::dead_anchor::command_anchors(&li.item);
        if anchors.is_empty() {
            continue;
        }
        with_anchors += 1;
        let found: Vec<(&str, Option<serve::dead_anchor::Reason>)> = anchors
            .iter()
            .map(|a| (*a, verdicts.entry((*a).to_string()).or_insert_with(|| judge.judge(a)).clone()))
            .collect();
        if found.iter().any(|(_, reason)| reason.is_none()) {
            continue;
        }
        let nowhere = li.item.bindings.iter().all(|b| {
            matches!(b, model::item::Binding::Target { kind: model::item::TargetKind::Command, .. })
        });
        let class = found[0].1.as_ref().map(|r| r.class()).unwrap_or("");
        let what = found
            .iter()
            .filter_map(|(a, r)| r.as_ref().map(|r| format!("'{a}' - {}", r.short())))
            .collect::<Vec<_>>()
            .join("; ");
        let what = if nowhere { what } else { format!("{what} (the item has another binding)") };
        let project = li.item.project.clone().unwrap_or_else(|| "global".to_string());
        dead.push((nowhere, Rot { id: li.id.clone(), project, what }, class));
    }
    if dead.is_empty() {
        return format!(
            "command anchors never fired: none - of {with_anchors} live item(s) with command anchors, every one has an anchor that fired (at a call or at the owner's prompt), one a call can reach, or one that could not be judged"
        );
    }
    if thor_core::copy_mode::is_copy(db) {
        // A copy cannot edit a note, so a long list of fixes would only worry its owner.
        return format!(
            "command anchors never fired: NOTE (nothing is wrong here): {} of {with_anchors} live item(s) have only anchors that never fired. This is a read-only copy, so they are not listed and cannot be fixed on this machine; the main machine's doctor lists them",
            dead.len()
        );
    }
    dead.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    let nowhere = dead.iter().filter(|d| d.0).count();
    let mut by_class: std::collections::BTreeMap<&str, usize> = Default::default();
    for d in &dead {
        *by_class.entry(d.2).or_default() += 1;
    }
    let classes = by_class.iter().map(|(c, n)| format!("{n} {c}")).collect::<Vec<_>>().join(", ");
    let rot: Vec<Rot> = dead.into_iter().map(|d| d.1).collect();
    let mut lines = vec![format!(
        "command anchors never fired: {} of {with_anchors} live item(s) with command anchors have ONLY anchors that never fired - no real call started with any of them and no prompt of the owner's contained them ({nowhere} of these have no other binding, so only the owner typing the phrase can fire them; by class: {classes}). As a command an anchor matches only a call that starts with it, so each is named with the class of why a call cannot reach it - judged against this shell's PATH, THOR's own bin folder and the real calls in the log. Decide for each: a command (put the program word first, or use the whole tool name), a keyword the owner types (leave it), or a file or an action (bind a path or a moment instead); revise it or retract it, each one named below",
        rot.len()
    )];
    lines.extend(name_rot("command anchor never fired", &rot, full));
    lines.join("\n")
}

/// Doctor's volume lines: for the last 24 hours and 7 days, how many
/// facts were shown in full and how many repeats were left out, the five most
/// shown facts, and how many Stops held a turn per session on average - so the
/// owner sees whether sessions get nagged. Read from the sidecar the hooks
/// keep (`serve::volume`); nothing is written.
pub fn volume_lines(db: &Path) -> Vec<String> {
    serve::volume::lines(db, serve::time::now_unix())
}
