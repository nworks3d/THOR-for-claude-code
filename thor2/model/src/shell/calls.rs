use super::*;

/// The words that ask a program about itself and run nothing.
const HELP_WORDS: &[&str] = &["--help", "-h", "-?", "/?", "help", "--version", "-V"];

/// Whether `seg`, reached by `anchor`, is a pure help or version call: every
/// word after the anchor is one of `--help`, `-h`, `-?`, `/?`, `help`,
/// `--version`, `-V`, and there is at least one. Such a call asks the program
/// about itself and runs nothing, so no forbidden, requires or owner-approval
/// check refuses it (see also `is_inert_call`, which adds the calls that carry
/// `--help` or are a dry run).
pub fn is_pure_help_call(anchor: &str, seg: &Segment) -> bool {
    rest_after(anchor, seg).is_some_and(|rest| !rest.is_empty() && rest.iter().all(|w| HELP_WORDS.contains(&w.as_str())))
}

/// Claude Code's own tools that a rule can be anchored to by name. Their
/// calls carry no command (`tool_segment`), so a shell word spelled the same
/// is not the tool.
const TOOL_NAMES: &[&str] = &[
    "Agent", "Artifact", "ArtifactComments", "ArtifactData", "AskUserQuestion", "Edit", "EnterPlanMode", "ExitPlanMode",
    "Glob", "Grep", "Monitor", "NotebookEdit", "Read", "SendMessage", "Skill", "Task", "TaskStop", "TodoWrite",
    "ToolSearch", "WebFetch", "WebSearch", "Workflow", "Write",
];

/// Whether `anchor` is spelled as one of the tools (`TOOL_NAMES`, or an
/// `mcp__` tool), case exact.
pub fn names_a_tool(anchor: &str) -> bool {
    let first = anchor.split_whitespace().next().unwrap_or("");
    first.starts_with("mcp__") || TOOL_NAMES.contains(&first)
}

/// [`anchor_reaches`] as the guards read it: a tool's pseudo-segment is
/// reached only by an anchor spelled as the tool (always so in
/// `anchor_reaches`), and a shell command is never reached by an anchor
/// spelled as a tool - a shell word `agent` is not the Agent tool.
pub fn reaches_call(anchor: &str, seg: &Segment) -> bool {
    (seg.tool || !names_a_tool(anchor)) && anchor_reaches(anchor, seg)
}

/// Whether a requires rule anchored at `anchor` is answered by the deadline
/// of the tool that carries `seg`: a loop keyword asks for a bound, and a
/// segment of a call the tool itself ends at a deadline (`bounded`) has one.
pub fn bounds_a_loop(anchor: &str, seg: &Segment) -> bool {
    seg.bounded && matches!(anchor.trim().to_lowercase().as_str(), "until" | "while")
}

/// Whether `--help` is the FIRST word after `anchor` (or the second, after one
/// subcommand word such as `up` in `docker compose up --help`), before a bare
/// `--`. That is how a program is asked for its help. A script given other
/// arguments first (`node tools/push.mjs 10.0.0.9 --help`) or another flag first
/// (`--live --help`) may ignore the flag and run, so it stays judged
/// the exemption must not trust `--help` anywhere in a segment).
fn asks_for_help_first(anchor: &str, seg: &Segment) -> bool {
    let Some(rest) = rest_after(anchor, seg) else { return false };
    let rest: Vec<&String> = rest.iter().take_while(|w| *w != "--").collect();
    let subcommand = |w: &str| !w.is_empty() && w.len() <= 20 && w.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !w.starts_with('-');
    match rest.as_slice() {
        [first, ..] if first.as_str() == "--help" => true,
        [first, second, ..] if subcommand(first) && second.as_str() == "--help" => true,
        _ => false,
    }
}

/// Whether `seg` is an invocation that does nothing: it asks the program
/// for its help (`--help` first after the anchor, see `asks_for_help_first`,
/// before a bare `--`), is a pure
/// help or version call (`is_pure_help_call`), is a `git push` that is a
/// dry run (`--dry-run`, or `-n`, which means the same for push and only for
/// push - `git commit -n` skips hooks, and never right after an option that
/// takes a value, as in `git push -o -n`), or is a PowerShell cmdlet call that
/// carries `-WhatIf` (not `-WhatIf:$false`, which forces the action; and not
/// for `git`, `gh` or any other program, where it is only a word). A forbidden, requires
/// or owner-approval rule never refuses such a segment: nothing it forbids
/// or demands an answer for happens. A flat segment (a call too large to be
/// read in full) is never inert.
pub fn is_inert_call(anchor: &str, seg: &Segment) -> bool {
    if is_pure_help_call(anchor, seg) {
        return true;
    }
    if seg.flat {
        return false;
    }
    let before_end = |words: &[String]| -> Vec<String> { words.iter().take_while(|w| *w != "--").cloned().collect() };
    let words = before_end(&seg.words);
    let head = before_end(&seg.head);
    if head.first().is_some_and(|w| is_cmdlet_name(w)) && has_what_if_flag(&words) {
        return true;
    }
    if asks_for_help_first(anchor, seg) {
        return true;
    }
    let git = head.first().is_some_and(|w| w.eq_ignore_ascii_case("git"));
    // A commit that only shows what it would hold: `--dry-run` as a flag of the commit itself
    // (never `-n`, which skips the hooks of a real commit).
    (git && head.get(1).map(String::as_str) == Some("push") && has_push_dry_run_flag(&head[2..]))
        || (git && head.get(1).map(String::as_str) == Some("commit") && has_commit_dry_run_flag(&head[2..]))
}

/// `git commit` options that take the next word as their value: that word is the message, a
/// file or a name, never a flag of the commit.
const COMMIT_VALUE_OPTIONS: &[&str] =
    &["-m", "--message", "-F", "--file", "-C", "-c", "--reuse-message", "--reedit-message", "--author", "--date", "-t", "--template", "--fixup", "--squash", "--cleanup", "--pathspec-from-file"];

/// `--dry-run` as a flag of the commit itself, not as the value of an option that takes one.
/// `after_commit` holds the words after `git commit`.
fn has_commit_dry_run_flag(after_commit: &[String]) -> bool {
    let mut words = after_commit.iter();
    while let Some(w) = words.next() {
        if w == "--dry-run" {
            return true;
        }
        if COMMIT_VALUE_OPTIONS.contains(&w.as_str()) {
            words.next();
        }
    }
    false
}

/// Whether `word` is spelled as a PowerShell cmdlet (Verb-Noun, such as
/// `Remove-Item`): the only kind of command whose `-WhatIf` is a dry run. A
/// program like `git` or `gh` has no such flag, so there it is just a word.
pub fn is_cmdlet_name(word: &str) -> bool {
    let mut parts = word.split('-');
    let (Some(verb), Some(noun), None) = (parts.next(), parts.next(), parts.next()) else { return false };
    let plain = |p: &str| p.len() >= 2 && p.chars().all(|c| c.is_ascii_alphabetic());
    plain(verb) && plain(noun)
}

/// PowerShell parameters whose value may be any word, `-WhatIf` included.
const WHAT_IF_VALUE_PARAMS: &[&str] = &["-argumentlist", "-args", "-value", "-message", "-command", "-inputobject"];

/// A word that is `-WhatIf` as a flag of its own (not `-WhatIf:$false`), and
/// not the value of a parameter that takes a free-form value.
fn has_what_if_flag(words: &[String]) -> bool {
    words.iter().enumerate().any(|(i, w)| {
        let is_flag = w.eq_ignore_ascii_case("-whatif") || w.eq_ignore_ascii_case("-whatif:$true");
        let is_value = i > 0 && WHAT_IF_VALUE_PARAMS.contains(&words[i - 1].to_ascii_lowercase().as_str());
        is_flag && !is_value
    })
}

/// `git push` options that take the next word as their value, so that word is
/// never a flag of the push itself (`-o -n` hands `-n` to the server).
const PUSH_VALUE_OPTIONS: &[&str] = &["-o", "--push-option", "--receive-pack", "--exec", "--repo", "-c", "--upload-pack"];

/// `--dry-run` or `-n` as a flag of the push itself, not as the value of an
/// option that takes one. `after_push` holds the words after `git push`.
fn has_push_dry_run_flag(after_push: &[String]) -> bool {
    let mut words = after_push.iter();
    while let Some(w) = words.next() {
        if w == "--dry-run" || w == "-n" {
            return true;
        }
        if PUSH_VALUE_OPTIONS.contains(&w.as_str()) {
            words.next();
        }
    }
    false
}
