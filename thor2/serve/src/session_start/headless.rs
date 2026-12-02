use super::*;

/// A fact tagged this way is written for the owner's interactive chat (he
/// orchestrates through background agents, wants an answer before any agent,
/// pastes prompts) and is kept out of the session start and the prompt
/// injection of a headless session, such as `claude -p`. Field test
/// 6: a headless run was served such facts, delegated everything
/// to a background agent that could get no shell permission, and delivered
/// nothing. Facts that fire at a tool call or a file are not affected.
pub const INTERACTIVE_ONLY_TAG: &str = "interactive-only";

/// Whether a Claude Code entrypoint is a headless one. Claude Code names how
/// it was started in `CLAUDE_CODE_ENTRYPOINT` (and in every transcript line):
/// the owner's chats read `claude-desktop` or `cli`, `claude -p` reads
/// `sdk-cli`, the SDKs `sdk-ts` and `sdk-py`. Every `sdk...` one is headless.
pub fn entrypoint_is_headless(entrypoint: &str) -> bool {
    entrypoint.trim().to_ascii_lowercase().starts_with("sdk")
}

/// The environment variable Claude Code sets to `1` in a session a person reads (checked live in the
/// desktop app: `CLAUDE_CODE_ENTRYPOINT=claude-desktop` and `CLAUDE_CODE_SESSION_ATTENDED=1`).
pub const ATTENDED_ENV: &str = "CLAUDE_CODE_SESSION_ATTENDED";

/// THE ONE TEST FOR "A PERSON IS TYPING HERE": what a prompt may count as the owner's word, and what
/// moves the record of the setting files. A session is attended when it is not headless (the desktop
/// app, the terminal `claude` and the IDE extensions), or when Claude Code says so with `1` in
/// `CLAUDE_CODE_SESSION_ATTENDED`. `claude -p`, `sdk-cli`, `sdk-ts` and `sdk-py` without that marker
/// are not. A child process an assistant starts with a forged environment is not seen.
pub fn is_attended(entrypoint: &str, attended_marker: Option<&str>) -> bool {
    !entrypoint_is_headless(entrypoint) || attended_marker.is_some_and(|v| v.trim() == "1")
}

/// The entrypoint a transcript names, read from the head of its text.
pub fn entrypoint_in_transcript_head(head: &str) -> Option<String> {
    let at = head.find("\"entrypoint\":\"")? + "\"entrypoint\":\"".len();
    let value: String = head[at..].chars().take_while(|c| *c != '"').collect();
    (!value.is_empty()).then_some(value)
}

/// `items` without the interactive-only facts when the session is headless;
/// untouched otherwise.
pub fn for_session_kind(items: Vec<RankedItem>, headless: bool) -> Vec<RankedItem> {
    if !headless {
        return items;
    }
    items.into_iter().filter(|r| !r.item.tags.iter().any(|t| t == INTERACTIVE_ONLY_TAG)).collect()
}

/// What a headless session start left out, by ids.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub interactive_only: Vec<String>,
    pub answer_only: Vec<String>,
    /// Global facts a headless start cut to `HEADLESS_GLOBAL_CAP`.
    pub global_capped: Vec<String>,
}

/// The most global facts (no project) a headless session's start block carries.
/// This project's own facts are never counted against it. Field test 8: a small
/// project has few facts of its own, and the global "always" facts about
/// previews, browser panes and other areas filled the rest of a block for a
/// task they had nothing to do with. Chosen, not measured: eight is room for
/// the irreversible and costly rules of the whole house.
pub const HEADLESS_GLOBAL_CAP: usize = 8;

/// Whether the only thing besides `Always` that a fact is bound to is the
/// moment of answering or of claiming something done. Those moments fire
/// nowhere on their own, so such a fact reaches a session only through its
/// `Always`, and what it says is about the reply, which the Stop guard watches.
pub(crate) fn bound_only_to_the_reply(item: &model::item::Item) -> bool {
    use intent::Action::{Answer, ClaimDone};
    let others: Vec<&Binding> = item.bindings.iter().filter(|b| !matches!(b, Binding::Always)).collect();
    !others.is_empty() && others.iter().all(|b| matches!(b, Binding::Moment(Answer | ClaimDone)))
}

/// The start block's own filter: [`for_session_kind`], plus - for a
/// headless session - the facts bound only to the reply and the global
/// facts past `HEADLESS_GLOBAL_CAP`, and the ids of what was left out, so the volume record can say what a headless start did not
/// carry. An interactive session is served everything.
pub fn split_for_session_start(items: Vec<RankedItem>, headless: bool) -> (Vec<RankedItem>, LeftOut) {
    let mut left_out = LeftOut::default();
    if !headless {
        return (items, left_out);
    }
    let mut kept = Vec::with_capacity(items.len());
    for r in items {
        if r.item.tags.iter().any(|t| t == INTERACTIVE_ONLY_TAG) {
            left_out.interactive_only.push(r.id);
        } else if bound_only_to_the_reply(&r.item) {
            left_out.answer_only.push(r.id);
        } else {
            kept.push(r);
        }
    }
    // Of the global facts the heaviest stay (irreversible, costly, house style,
    // then the unweighted), in the order they came; this project's own all stay.
    let mut global: Vec<usize> = (0..kept.len()).filter(|&i| kept[i].item.project.is_none()).collect();
    if global.len() > HEADLESS_GLOBAL_CAP {
        global.sort_by_key(|&i| (kept[i].item.severity.map_or(3u8, |s| s as u8), i));
        let dropped: std::collections::BTreeSet<usize> = global[HEADLESS_GLOBAL_CAP..].iter().copied().collect();
        let mut index = 0;
        kept.retain(|r| {
            let keep = !dropped.contains(&index);
            index += 1;
            if !keep {
                left_out.global_capped.push(r.id.clone());
            }
            keep
        });
    }
    (kept, left_out)
}

/// Appended after the standing-rules block exactly once: right after Claude
/// Code has just summarized the conversation. A replay on two real sessions
/// found the one real miss was not a "tested" claim made carelessly, but one
/// made right after a `/compact` with nothing re-checked - the summary reads
/// like a fact but is a paraphrase, and paraphrases lose the difference
/// between "I ran this" and "the summary says I ran this". This never
/// blocks; it is additive text on the one surface that already fires at the
/// top of a session, addressed to the assistant rather than framed as one of
/// the owner's own stored rules (see `render::FRAMING_LINE`'s doc comment
/// for that other, narrower framing problem - this text is THOR's own,
/// not the owner's, so it does not need it).
pub use model::item::COMPACT_REMINDER;

/// `Some(COMPACT_REMINDER)` exactly when this SessionStart payload is the
/// main session's own (`is_subagent` false) and its `source` field reads
/// `"compact"`; `None` for every other source ("startup", "resume",
/// "clear", absent, or anything else) and `None` for a subagent payload
/// regardless of source.
///
/// The subagent check is defense in depth, not a live gate: Claude Code's
/// `SessionStart` never actually fires inside a subagent at all (confirmed
/// See `payload_is_from_a_subagent`'s own doc comment in
/// `bin/serve/payload.rs`, and `serve/tests/subagent_hook_behavior.rs` for the dead
/// code this same fact already retired once). Kept here anyway because this
/// function is a cheap, pure predicate that has no other way to prove its
/// own "never for a subagent" half except by being handed one - the same
/// reasoning `hook_once`'s other gates already apply at each of their own
/// call sites (see the module-level rule against a shared early return).
pub fn compact_reminder(source: Option<&str>, is_subagent: bool) -> Option<String> {
    if is_subagent || source != Some("compact") {
        return None;
    }
    Some(COMPACT_REMINDER.to_string())
}
