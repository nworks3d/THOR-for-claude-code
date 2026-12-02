use super::*;

/// Each shown fact with the values it is anchored to, for the excerpt of
/// where it fired (`deliver::record_delivery_around_anchors`).
/// Where a PROMPT fired an item, for the log: "(prompt)" and the anchor or
/// moment words of the item that this prompt matched - never the prompt's own
/// text, which is the owner's and must not land in an append-only log.
pub(crate) fn prompt_place(bindings: &[model::item::Binding], input: &ServeInput) -> String {
    let mut words: Vec<String> = Vec::new();
    for binding in bindings {
        let word = match binding {
            model::item::Binding::Moment(action) if input.moments.contains(action) => action.as_str().to_string(),
            model::item::Binding::Target { kind, value } if input.targets.contains(&(*kind, value.clone())) => {
                model::normalize::last_segment(&model::normalize::normalize_target(value)).to_string()
            }
            _ => continue,
        };
        if !words.contains(&word) {
            words.push(word);
        }
    }
    match words.is_empty() {
        true => "(prompt)".to_string(),
        false => format!("(prompt) {}", words.join(", ")),
    }
}

pub(crate) fn anchors_of(shown: &[RankedItem]) -> Vec<(String, Vec<String>)> {
    shown
        .iter()
        .map(|r| {
            let anchors = r
                .item
                .bindings
                .iter()
                .filter_map(|b| match b {
                    model::item::Binding::Target { value, .. } => Some(value.clone()),
                    _ => None,
                })
                .collect();
            (r.id.clone(), anchors)
        })
        .collect()
}

/// Everything the hook has resolved about one event before it hands it to the handler of that event.
pub(crate) struct HookCall<'a> {
    pub(crate) db_path: &'a Path,
    pub(crate) actor: &'a str,
    pub(crate) no_record: bool,
    pub(crate) copy: bool,
    pub(crate) remember_shown: bool,
    pub(crate) payload: Value,
    pub(crate) uncut_pieces: Vec<Value>,
    pub(crate) session_id: String,
    pub(crate) event_name: String,
    pub(crate) session_cwd: Option<PathBuf>,
    pub(crate) folder_project: Option<String>,
    pub(crate) session_project: Option<String>,
    pub(crate) hook_work: Option<usefulness::SessionWorkState>,
}

pub(crate) fn hook_inner(db_path: &Path, payload_text: Option<String>, actor: &str, no_record: bool) -> Option<HookOutput> {
    serve::trace::point("start");
    // A COPY store (marker beside it) never records: it behaves as `--no-record`,
    // except that the once-per-context counts and the telemetry sidecar still work.
    let copy = serve::store_dir::is_copy(db_path);
    let no_record = no_record || copy;
    let remember_shown = !no_record || copy;
    let _hold = serve::store_dir::hold_for(db_path, no_record);
    // `payload_text` is `Some` only when the caller already read stdin (see
    // `cmd_hook`'s `--diagnose` path, which has to read it to say anything
    // about it). stdin can only be consumed once, so it is read HERE for a
    // normal run and handed over for that one.
    let raw = match payload_text {
        Some(text) => text,
        None => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw).ok()?;
            raw
        }
    };
    let mut payload: Value = serde_json::from_str(&raw).ok()?;
    // A command too long to be read in one piece is kept as it came in, for the guards that
    // refuse: they read it piece by piece (`serve::input::pieces`), so the cut below hides
    // nothing from them.
    let uncut_pieces: Vec<Value> = serve::input::uncut_command(&payload)
        .map(|command| serve::input::pieces(&command).into_iter().map(|piece| serde_json::json!({ "command": piece })).collect())
        .unwrap_or_default();
    // Extreme input is cut before anything reads it (`serve::input::clamp_payload`).
    serve::input::clamp_payload(&mut payload);

    let event_name = payload
        .get("hook_event_name")
        .and_then(|v| v.as_str())
        .unwrap_or("PreToolUse")
        .to_string();

    let session_id = resolve_session_id(&payload);
    // The per-session state files stay small: note that this session is in use, and once a day
    // drop the entries of sessions unused for 90 days (`serve::session_upkeep`).
    if !no_record {
        let now = time::now_unix();
        serve::session_upkeep::touch(db_path, &session_id, now);
        if event_name == "SessionStart" {
            serve::session_upkeep::prune_if_due(db_path, now);
            // A failure of THOR's own hook that was the last line of a session whose Stop never
            // came again is recorded here, by any later session (`attest::record_held_hook_faults`).
            serve::attest::record_held_hook_faults_at(db_path);
        }
    }

    if event_name == "Stop" {
        return hook_stop(db_path, actor, no_record, copy, payload, session_id);
    }

    // The session's own working directory, and the two project answers
    // resolved from it - all resolved ONCE for every surface below. Claude
    // Code puts the session's working directory in "cwd" on every hook
    // payload; a payload without one falls back to this process' own
    // directory rather than assuming. `session_cwd` is kept (not just
    // consumed into a project key) because the hard guards
    // (`pre_tool_guard_block` below) also need a real filesystem root to
    // prove a check's own currency against - the top of its checkout
    // (`project::guard_root`), not the folder itself. An unresolvable
    // project means the global layer only (project::applies_to says why that
    // is the safe direction); an unresolvable cwd means that guard can never
    // prove currency for anything, so it never blocks either (see
    // `absent_guard::find_violation`'s own `root: Option<&Path>`).
    //
    // TWO PROJECT ANSWERS, on purpose. `folder_project` is the folder's own
    // answer: what a session is SHOWN (session start, the prompt and
    // pre-tool serving) stays scoped to where it stands. `session_project`
    // (`project::session_project`) falls back to the project this session
    // last worked in when the folder belongs to none - the answer the work
    // clock, the evaluation and the hard guards use, so a `cd` into a scratch
    // folder never switches a project's guards off (D4): its text guards
    // through this answer, its path guards through `project::guard_root`.
    let session_cwd = payload
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    let folder_project = session_cwd.as_deref().and_then(project::resolve_project);

    // THE EVALUATION DEBT'S OWN ACCRUAL (`usefulness::record_hook_event`,
    // fifth rewrite - see `usefulness`'s own "evaluation debt"
    // section): every hook event of a session inside a project counts
    // toward how long it has worked there, not only `Stop` (which also
    // calls this same function, in `hook_stop`) - `SessionStart`,
    // `UserPromptSubmit` and `PreToolUse` (this match's own three arms
    // below) all reach here first. Unconditioned by `is_subagent`, on
    // purpose: a subagent's own events still count as work of ITS session
    // (see that function's own doc comment) even though only a main
    // session's `Stop` can ever be blocked for it. Deliberately store-free -
    // it reads and writes only the small sidecar beside `db_path`, never
    // `EventStore::new` below - which is what keeps this affordable on
    // EVERY `PreToolUse` call rather than only at `Stop`.
    //
    // THE RISK CLASSIFICATION (sixth rewrite - see `usefulness`'s
    // own "the repeat's own risk" doc comment) is decided here, straight off
    // the raw payload, before the match below ever parses `tool_name`/
    // `file_path` for its own purposes: `usefulness::classify_hook_event`
    // needs nothing but these borrowed fields, all already sitting in
    // `payload` regardless of which of the three event shapes this actually
    // is - a field that means nothing for a given shape (`tool_name` on a
    // `SessionStart`, `source` on a `PreToolUse`) simply reads back empty/
    // `None` and classifies as `Other`, exactly as it should. `command` is
    // read the same generic way the informational surface below already
    // does (`absent_guard::proposed_command` - "nothing here hard-codes
    // that name"), so a `Bash` or `PowerShell` call alike is recognised.
    // The same fallback the Stop arm uses: work done after a `cd` into a
    // folder that belongs to no project still counts toward the project this
    // session was working in. The evaluation and the hard guards below use
    // this same answer; only serving keeps the folder's own.
    serve::trace::point("before the session's project");
    let session_project = project::session_project(db_path, &session_id, session_cwd.as_deref());
    // This session's accrued work in its project, as of this very event: what
    // a skill call opening the evaluation routine is judged by (whether the
    // evaluation is due now, `skill_call_answer`).
    let hook_work = if session_project.is_some() {
        let hook_tool_input = payload.get("tool_input");
        let hook_tool_name = payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or("");
        let hook_file_path = hook_tool_input.and_then(|t| t.get("file_path")).and_then(|v| v.as_str());
        let hook_command = absent_guard::proposed_command(hook_tool_input);
        let hook_source = payload.get("source").and_then(|v| v.as_str());
        let event_kind = usefulness::classify_hook_event(&event_name, hook_tool_name, hook_file_path, hook_command, hook_source);
        usefulness::record_hook_event(db_path, session_project.as_deref(), &session_id, false, time::now_unix(), event_kind)
    } else {
        None
    };

    serve::trace::point("after the work record");
    // LEFTOVER SCRIPTS (`serve::leftover_scripts`): a script file this call is
    // about to write outside any git repository is noted, when the owner named
    // a tools folder, so the turn end can ask what to keep. Every other call
    // costs a tool-name comparison and an extension check, no disk read.
    if event_name == "PreToolUse" {
        serve::leftover_scripts::record_write(
            db_path,
            &session_id,
            payload.get("agent_id").and_then(|v| v.as_str()),
            payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or(""),
            payload.get("tool_input"),
            session_cwd.as_deref(),
            time::now_unix(),
        );
    }

    serve::trace::point("before the store is opened");
    let store = serve::store_dir::open_for_hook(db_path)?;

    serve::trace::point("store open");
    let call = HookCall {
        db_path,
        actor,
        no_record,
        copy,
        remember_shown,
        payload,
        uncut_pieces,
        session_id,
        event_name,
        session_cwd,
        folder_project,
        session_project,
        hook_work,
    };
    match call.event_name.as_str() {
        "SessionStart" => hook_session_start(call, store),
        "UserPromptSubmit" => hook_prompt(call, store),
        _ => hook_pre_tool(call, store),
    }
}
