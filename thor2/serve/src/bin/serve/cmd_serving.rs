use super::*;

/// `render::render_text`'s own block, with one extra marker line spliced in
/// right after each shown item's bullet whose check classifies as a
/// prohibition for `command`/`content` - never touching `render_text`
/// itself, whose output the hook channel hands the model BYTE FOR BYTE (see
/// `hook_output_json`'s own doc comment and tests). `render_text` is the one
/// shared renderer for `check`, `hook` and `prompt` alike; marking inside it
/// would leak this work's own marker into the hook's `additionalContext`,
/// which must never change. So this walks the ALREADY-RENDERED block's own
/// lines instead and inserts a short, separate line - never rewriting or
/// removing one that was already there - for every id `classify_moment`
/// calls a prohibition. `check` and `hook` therefore agree on which items
/// are prohibitions only because both ultimately call the SAME classifier;
/// only `check`'s own prose is ever marked with it.
///
/// THEN, UNDERNEATH THE EXISTING BLOCK, UNCHANGED: one more line per
/// prohibition among `all` that is NOT in `shown` - the gap where a rule,
/// outranked at its own anchor by heavier items, never appeared in the
/// block, so anything reading only the block concluded nothing was wrong.
/// The block itself - every line the loop above
/// produces - is never touched by this second pass; it only ever appends
/// after it, one line per outranked prohibition, naming the rule, the
/// matched literal, and why it is missing from the block above.
pub(crate) fn mark_prohibitions(block: &str, all: &[RankedItem], shown: &[RankedItem], command: &str, content: Option<&str>) -> String {
    let verdicts = absent_guard::classify_moment(all, command, content);
    let mut lines: Vec<String> = Vec::new();
    for line in block.lines() {
        // `render_text`'s own bullet shape is `"- [{id}] {text}"` - the id
        // sits between the first `[` and the first `]` after it, whatever it
        // contains (a project-prefixed id carries its own `:`).
        let bullet_id = line.strip_prefix("- [").and_then(|rest| rest.split(']').next());
        lines.push(line.to_string());
        let Some(id) = bullet_id else { continue };
        let verdict = verdicts.iter().find(|(vid, _)| vid == id).map(|(_, v)| v);
        if let Some(absent_guard::Verdict::Prohibition { literal }) = verdict {
            lines.push(format!("  [PROHIBITS] matched \"{literal}\""));
        }
    }
    let shown_ids: std::collections::HashSet<&str> = shown.iter().map(|r| r.id.as_str()).collect();
    for (id, verdict) in &verdicts {
        if shown_ids.contains(id.as_str()) {
            continue; // already marked above, inside the block itself
        }
        let absent_guard::Verdict::Prohibition { literal } = verdict else { continue };
        let text = all.iter().find(|r| &r.id == id).map(|r| r.item.text.as_str()).unwrap_or("");
        lines.push(format!(
            "[NOT SHOWN] rule {id} (\"{text}\") also forbids this - matched \"{literal}\" - but is not \
             shown above because heavier items hold the block"
        ));
    }
    lines.join("\n")
}

pub(crate) fn cmd_check(db_path: &Path, input: &ServeInput, json: bool) {
    if input.is_empty() {
        if json {
            println!("[]");
        } else {
            println!("no intent detected - nothing would fire");
        }
        return;
    }
    let store = open_store_or_die(db_path);
    let served = serve::serve(&store, input);
    let command = input.command.as_deref().unwrap_or("");
    if json {
        let shown_ids: std::collections::HashSet<&str> =
            served.selection.shown.iter().map(|r| r.id.as_str()).collect();
        print_json_rows(&check_rows(&served.all, &shown_ids, command, None));
        return;
    }
    if input.moments.is_empty() {
        println!("detected: (no action; matching on target only)");
    } else {
        println!("detected: {}", input.moments.iter().map(Action::as_str).collect::<Vec<_>>().join(", "));
    }
    match render::render_text(&served.selection, input) {
        Some(block) => println!("\n{}", mark_prohibitions(&block, &served.all, &served.selection.shown, command, None)),
        None => println!("\n(no item governs this)"),
    }
}

/// One item's two-line description in `why`'s own prose form, plus - only
/// when `classify_item` calls it a prohibition for `command` - a short
/// third line marking it. Split out of `cmd_why` so a test can inspect the
/// exact lines it produces without capturing real stdout; every original
/// line stays exactly as it always read (see this file's own `mark_
/// prohibitions` for the identical guarantee on `check`'s side).
pub(crate) fn why_lines(all: &[RankedItem], shown_ids: &std::collections::HashSet<&str>, command: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for ranked in all {
        let mark = if shown_ids.contains(ranked.id.as_str()) { " " } else { "-" };
        let severity = ranked.item.severity.map(|s| format!("{s:?}")).unwrap_or_else(|| "none".to_string());
        lines.push(format!("{mark} [{severity}] {}", ranked.item.text));
        lines.push(format!("    id {}   kind {:?}", ranked.id, ranked.item.kind));
        if let absent_guard::Verdict::Prohibition { literal } = absent_guard::classify_item(&ranked.item, command, None) {
            lines.push(format!("    [PROHIBITS] matched \"{literal}\""));
        }
    }
    lines
}

pub(crate) fn cmd_why(db_path: &Path, input: &ServeInput, json: bool) {
    let store = open_store_or_die(db_path);
    let served = serve::serve(&store, input);
    let command = input.command.as_deref().unwrap_or("");
    let shown_ids: std::collections::HashSet<&str> =
        served.selection.shown.iter().map(|r| r.id.as_str()).collect();
    if json {
        print_json_rows(&check_rows(&served.all, &shown_ids, command, None));
        return;
    }
    println!("{} item(s) apply; the block would show {}.\n", served.all.len(), served.selection.shown.len());
    for line in why_lines(&served.all, &shown_ids, command) {
        println!("{line}");
    }
}

// --------------------------------------------------- surface 1: session start

/// Preview of surface 1: prints every Always item (global plus `project`),
/// full and never capped. Does not record a delivery - only `hook`'s
/// SessionStart branch does that (see `hook_once`'s own doc comment). Prints
/// the resolved project first, so a person can see what `project::
/// resolve_project` decided (marker file, git root, or neither) without
/// reading source.
pub(crate) fn cmd_session_start(db_path: &Path, project: Option<&str>) {
    let store = open_store_or_die(db_path);
    println!("project: {}", project.unwrap_or("(none - global only)"));
    let candidates = serve::live::always_candidates(&store);
    let decay = DecayContext::load(&store);
    let items = serve::decay::retain_live(session_start::select(&candidates, project), &decay);
    match session_start::render(&items) {
        Some(block) => println!("{block}"),
        None => println!("(no standing rules apply)"),
    }
}

// -------------------------------------------------------- surface 3: prompt

/// Preview of surface 3: prints what a raw prompt resolves to, or says so
/// plainly when it resolves to nothing. Does not record a delivery - only
/// `hook`'s UserPromptSubmit branch does that.
pub(crate) fn cmd_prompt(db_path: &Path, text: &str) {
    let store = open_store_or_die(db_path);
    let candidates = serve::live::live_items(&store);
    let input = prompt::resolve(text, &candidates);
    if input.is_empty() {
        println!("nothing resolves - no moment and no declared target was named");
        return;
    }
    let decay = DecayContext::load(&store);
    let all = serve::decay::retain_live_at(serve::rank::select(&candidates, &input), &decay, &input);
    let selection = render::cap(all);
    match render::render_text(&selection, &input) {
        Some(block) => println!("{block}"),
        None => println!("(no item governs this)"),
    }
}
