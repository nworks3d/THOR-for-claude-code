use super::*;

/// `Debug` only - for a test failure message (`{other:?}`); nothing in
/// production ever formats a `HookOutput`, each variant is rendered by hand
/// in `cmd_hook`.
#[derive(Debug)]
pub(crate) enum HookOutput {
    /// An injection surface's block, wrapped by the caller as
    /// `hookSpecificOutput.additionalContext`.
    ///
    /// `verdicts` is a SEPARATE, top-level sibling of that
    /// same JSON, never mixed into `block`/`additionalContext` itself - see
    /// `hook_output_json`'s own doc comment for why the two must never touch:
    /// `additionalContext` is what Claude Code hands the model verbatim, and
    /// this field exists for a DIFFERENT reader, a program driving a local
    /// model that already calls this channel per action and wants the same
    /// prohibition/advice verdicts `check --json`/`why --json` document,
    /// without spawning a second process. One row per item in `block` -
    /// `absent_guard::classify_moment` run over the exact items selected for
    /// this call, translated by `check_rows`.
    Context { event_name: String, block: String, verdicts: Vec<CheckRow> },
    /// An injection block PLUS a one-line notice for the OWNER.
    ///
    /// WHY A SECOND AUDIENCE AT SESSION START. A memory decays while nobody
    /// is writing: files move, and the anchors that pointed at them stop
    /// firing. The health check counts that, but a count in a command
    /// somebody has to run is exactly the suggestion this project keeps
    /// refusing to rely on - the owner never once saw it, because he never
    /// ran it. This carries the same block to the model and, only when
    /// something is actually wrong, one line to him.
    ///
    /// `verdicts` - see `Context`'s own doc comment just above; the same
    /// field, for the same reason, on this variant's own `block`.
    ContextWithNotice { event_name: String, block: String, notice: String, verdicts: Vec<CheckRow> },
    /// A verdict, printed verbatim - `{"decision":"block","reason":...}`.
    /// Asks the model to reconsider (Stop) or refuses a tool call
    /// (PreToolUse) rather than adding to its context. Three surfaces share
    /// this shape: the Response Guard (`respond`, Stop), and Lane C's
    /// capture guard C2 (Stop, `capture::decide_stop`) and C3 (PreToolUse,
    /// `capture::sink_verdict`'s `Block` case) - see `serve::capture`'s own
    /// doc comment.
    Decision(Value),
    /// A WARN-tier verdict at Stop (`respond::GuardVerdict::warn_reason`):
    /// visible text that must NEVER stop the turn - the third verdict
    /// SPEC-ENFORCEMENT.md 1.1 names, that before this variant existed had no
    /// way to reach the owner at all (a rulebook rule could already carry
    /// `"tier":"warn"` and `respond::guard_verdict` would already compute the
    /// text, but nothing ever read `GuardVerdict::warn_reason` - see
    /// `respond/opt_in.rs`'s own "WARN TIER" section for the state this left off
    /// at, and `hook_once`'s `Stop` arm below for where this is now built).
    ///
    /// `cmd_hook` renders this as a top-level `systemMessage` ONLY: a line
    /// for the OWNER, never `hookSpecificOutput.additionalContext`, and never
    /// a `"decision"` key - a WARN must not be readable as a block.
    ///
    /// WHY NO `additionalContext`: at
    /// `Stop` Claude Code documents that field as "non-error feedback that
    /// continues the conversation... so Claude can act on the feedback". A
    /// Stop line that said "this Stop does not hold the turn again" went out
    /// with it, exit 0, and every Stop was answered by another model turn
    /// and another Stop, nine times, until Claude Code overrode the hook
    /// ("blocked the turn from ending 9 consecutive times"). An earlier
    /// version of this comment read "continues" as "next turn"; the
    /// transcript shows it is this one. So a notice that does not hold the
    /// turn - the Response Guard's warning, the void notice, "running in
    /// session X", "report still owed" - goes out as `systemMessage` alone.
    /// What must reach the model goes out as a block, with its loop guard.
    Warn { text: String },
}

impl HookOutput {
    /// A verdict that holds the turn: `{"decision":"block","reason":...}`.
    pub(crate) fn block(reason: impl Into<String>) -> Self {
        HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason.into() }))
    }
}

/// The JSON `cmd_hook` writes to stdout for one `HookOutput` - split out of
/// `cmd_hook` itself so a test can inspect the exact value a payload
/// produces without going through the real process, which calls
/// `std::process::exit` unconditionally and so can never be driven from a
/// unit test directly. The match is exhaustive over every variant
/// `HookOutput` has today, so a future variant fails to compile here rather
/// than silently printing nothing.
///
/// `verdicts` (`Context`/`ContextWithNotice` only) is written as a TOP-LEVEL
/// sibling of `hookSpecificOutput`, never folded inside it and never mixed
/// into `additionalContext`/`block` itself - seeing both keys is how a
/// program that already calls this channel per action gets the same
/// prohibition/advice rows `check --json`/`why --json` document without a
/// second process, while `additionalContext` keeps carrying exactly the text
/// it always did for Claude Code, byte for byte (see `hook_verdicts_never_
/// change_the_additional_context_text` and `a_path_bound_forbidden_item_
/// reaches_the_hook_as_a_prohibition_without_touching_additional_context`
/// below for the proof). Every variant produces a value - unlike
/// `HookOutput` itself, which `hook_once` may not even return at all
/// (`Option<HookOutput>`), this function only ever runs once a caller
/// already has one in hand, so there is nothing left for it to say "nothing"
/// about; it returns `Value`, never `Option<Value>`.
pub(crate) fn hook_output_json(output: HookOutput) -> Value {
    match output {
        HookOutput::Context { event_name, block, verdicts } => serde_json::json!({
            "hookSpecificOutput": {
                "hookEventName": event_name,
                "additionalContext": render::within_hook_limit(&block),
            },
            "verdicts": verdicts,
        }),
        HookOutput::ContextWithNotice { event_name, block, notice, verdicts } => serde_json::json!({
            "systemMessage": notice,
            "hookSpecificOutput": {
                "hookEventName": event_name,
                "additionalContext": render::within_hook_limit(&block),
            },
            "verdicts": verdicts,
        }),
        // The Response Guard's verdict is its own top-level shape, printed
        // verbatim - never wrapped in additionalContext, and no `verdicts`
        // sibling either: a BLOCK already IS the refusal, so there is
        // nothing left for an advisory classifier to add.
        HookOutput::Decision(v) => v,
        // A WARN-tier verdict or a notice at Stop: a top-level `systemMessage`
        // for the owner and nothing else. NOT `additionalContext`: at Stop
        // that field continues the conversation, so it would hold the turn
        // (see `HookOutput::Warn`'s own doc comment for the field case).
        HookOutput::Warn { text } => serde_json::json!({ "systemMessage": text }),
    }
}
