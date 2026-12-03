use super::*;

/// The calls sidecar, beside the store.
pub const CALLS_FILE: &str = "real-calls.jsonl";
/// The replies sidecar, beside the store.
pub const REPLIES_FILE: &str = "real-replies.jsonl";
/// How far each transcript file was read.
pub const CURSOR_FILE: &str = "real-calls-cursor.json";

/// How long a line is kept.
pub const KEEP_DAYS: i64 = 30;
/// The size each file is cut back to (its oldest lines go) once it is over.
///
/// Thirty days of a heavy machine (150,000 calls) come to about 130 MB at the
/// clips below, so 144 MB keeps all of them; a lighter machine keeps far less.
pub const CALLS_CAP_BYTES: u64 = 144 * 1024 * 1024;
pub const REPLIES_CAP_BYTES: u64 = 32 * 1024 * 1024;

/// A text in the input of a call a guard reads (a shell command, a file
/// write, an agent's brief) is cut here (and the call marked `cut`), so one
/// pasted file cannot fill the corpus.
pub const STRING_CLIP: usize = 6_000;
/// A text in the input of any other tool is cut much shorter: no rule reads a
/// page the call asked for, only the few words that name it.
pub const OTHER_TOOL_CLIP: usize = 1_500;

/// How much of each text of `tool`'s input is kept.
pub(crate) fn clip_for(tool: &str) -> usize {
    let reads_text = matches!(tool, "Bash" | "PowerShell" | "Write" | "Edit" | "MultiEdit" | "NotebookEdit" | "Agent" | "Task" | "Workflow")
        || tool.starts_with("mcp__thor__");
    if reads_text {
        STRING_CLIP
    } else {
        OTHER_TOOL_CLIP
    }
}
/// A whole line over this is not one a call can come from (an image, a dump).
pub(crate) const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;
/// A call whose cut input is still over this is kept without its input.
pub(crate) const MAX_ROW_BYTES: usize = 48 * 1024;
/// The first read of a transcript file reaches back this far at most.
pub const FIRST_READ_BYTES: u64 = 8 * 1024 * 1024;
/// What one Stop spends reading transcripts for the corpus.
pub const STOP_BUDGET_MS: u64 = 1_000;
/// A reader looks at the clock once per this many lines: often enough to stop on time, rarely
/// enough that the clock is not the cost.
pub(crate) const LINES_PER_CLOCK_CHECK: u32 = 256;
/// The buffer a transcript is read through.
pub(crate) const READ_BUFFER_BYTES: usize = 256 * 1024;
/// How much of a transcript the first read of a back-fill takes: more than a Stop's
/// `FIRST_READ_BYTES`, because a back-fill has the time for it.
pub(crate) const BACKFILL_FIRST_READ_BYTES: u64 = 256 * 1024 * 1024;
/// A back-fill reads this many files, then saves its cursor, so a budget that ends mid-way loses
/// nothing.
pub(crate) const BACKFILL_FILES_PER_SAVE: usize = 40;
/// Two copies of one reply (a live Stop and a back-fill) are one when they are this close in time.
pub(crate) const TWIN_REPLY_SECS: i64 = 120;
/// A file may run this far over its cap (a quarter of it) before an append prunes it; the sweep
/// keeps files to their cap in the ordinary way, so this is only the safety net.
pub(crate) const PRUNE_SLACK_DIVISOR: u64 = 4;

/// A reply is cut here (and marked `cut`; a cut reply is never replayed).
pub const REPLY_CLIP: usize = 24_000;
/// The owner's prompt, cut.
pub(crate) const PROMPT_CLIP: usize = 3_000;
/// One command of the turn's list, cut; and how many are kept.
pub(crate) const COMMAND_CLIP: usize = 500;
pub(crate) const COMMANDS_KEPT: usize = 200;
/// What the guard said at the time, cut.
pub(crate) const WHY_CLIP: usize = 700;

pub fn calls_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, CALLS_FILE)
}

pub fn replies_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, REPLIES_FILE)
}

pub(crate) fn cursor_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, CURSOR_FILE)
}

pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}

/// One tool call (`k:"c"`), or the late result of one (`k:"r"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallRow {
    /// "c" a call, "r" a result that arrived after the call's own line.
    pub k: String,
    /// The tool call's id, as Claude Code names it.
    pub id: String,
    /// When it was made, unix seconds.
    #[serde(default)]
    pub t: i64,
    /// The first 8 characters of the session id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub s: String,
    /// Made by a subagent.
    #[serde(default, skip_serializing_if = "is_false")]
    pub a: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tool: String,
    /// The folder the call ran in.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    /// The project the call ran in: the folder's own, else the one the session
    /// last worked in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<String>,
    /// The name of the transcript's project folder, kept only when no project
    /// was found: a replay then has something to guess from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<String>,
    /// The tool input, redacted and cut.
    #[serde(default, skip_serializing_if = "Value::is_null", rename = "in")]
    pub input: Value,
    /// The rules THOR's hook refused it under.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub r: Vec<String>,
    /// Another hook refused it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub oth: bool,
    /// The call ran and succeeded (`true`), or did not (`false`); unknown when
    /// no result has been seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// A hook attached context to the call: a hook was alive in its session.
    #[serde(default, skip_serializing_if = "is_false")]
    pub h: bool,
    /// Some text in the input was cut.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cut: bool,
    /// The build of THOR that recorded it at a Stop (`BUILD_ID`); empty for a
    /// call read back from a transcript, whose engine is unknown. The hook's
    /// answer to a call is only comparable with a replay by the same build.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub b: String,
}

/// One reply the Response Guard judged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplyRow {
    pub t: i64,
    /// The first 8 characters of the session id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub s: String,
    /// A subagent's reply.
    #[serde(default, skip_serializing_if = "is_false")]
    pub a: bool,
    /// The owner reads this agent's answer himself (`owner_reads_answer`).
    #[serde(default, skip_serializing_if = "is_false")]
    pub o: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    pub reply: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt: String,
    /// `respond::turn_commands`: the commands the turn ran and a `[tool] Name`
    /// marker for every other tool that looked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cmds: Vec<String>,
    /// The guard held the turn for this reply.
    #[serde(default, skip_serializing_if = "is_false")]
    pub held: bool,
    /// The guard warned about it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub warn: bool,
    /// What the guard said, cut.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// The reply was cut at `REPLY_CLIP`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cut: bool,
    /// The build of THOR that judged it (`BUILD_ID`); empty for a reply read
    /// back from a transcript.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub b: String,
}

pub(crate) fn clip(text: &str, max_chars: usize) -> (String, bool) {
    if text.chars().count() <= max_chars {
        return (text.to_string(), false);
    }
    (text.chars().take(max_chars).collect(), true)
}

/// `value` with every text redacted as the log redacts a command and cut at
/// `STRING_CLIP`; whether anything was cut.
pub(crate) fn scrubbed(value: &Value, limit: usize, cut: &mut bool) -> Value {
    match value {
        Value::String(s) => {
            let (text, was_cut) = clip(s, limit);
            *cut |= was_cut;
            Value::String(crate::deliver::redact_secrets(&text))
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| scrubbed(v, limit, cut)).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), scrubbed(v, limit, cut))).collect()),
        other => other.clone(),
    }
}

/// What the Stop knows of one reply the guard judged, for `reply_row`.
#[derive(Clone, Copy)]
pub struct ReplyJudged<'a> {
    pub t: i64,
    pub session: &'a str,
    pub subagent: bool,
    pub owner_reads: bool,
    pub cwd: &'a str,
    pub reply: &'a str,
    pub prompt: &'a str,
    pub commands: &'a [String],
    pub held: bool,
    pub warn: bool,
    pub why: &'a str,
}

/// The reply row for one reply the guard judged. `reply`, `prompt` and
/// `commands` are what the Stop already read; nothing is read again here.
pub fn reply_row(judged: &ReplyJudged) -> ReplyRow {
    let ReplyJudged { t, session, subagent, owner_reads, cwd, reply, prompt, commands, held, warn, why } = *judged;
    let (reply, cut) = clip(reply, REPLY_CLIP);
    ReplyRow {
        t,
        s: session.chars().take(8).collect(),
        a: subagent,
        o: owner_reads,
        cwd: cwd.to_string(),
        reply: crate::deliver::redact_secrets(&reply),
        prompt: crate::deliver::redact_secrets(&clip(prompt, PROMPT_CLIP).0),
        cmds: commands
            .iter()
            .take(COMMANDS_KEPT)
            .map(|c| crate::deliver::redact_secrets(&clip(c, COMMAND_CLIP).0))
            .collect(),
        held,
        warn,
        why: clip(why, WHY_CLIP).0,
        cut,
        b: crate::BUILD_ID.to_string(),
    }
}
