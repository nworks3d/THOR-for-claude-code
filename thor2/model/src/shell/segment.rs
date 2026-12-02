use super::*;

/// The shell a command line is written for. A PowerShell tool call is read as
/// PowerShell; everything else (Bash, and every reader with no tool name) as sh.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Dialect {
    #[default]
    Sh,
    PowerShell,
}

/// The dialect of a tool call's command: PowerShell for the PowerShell tool,
/// sh for every other name.
pub fn dialect_for(tool_name: &str) -> Dialect {
    if tool_name.eq_ignore_ascii_case("powershell") {
        Dialect::PowerShell
    } else {
        Dialect::Sh
    }
}

/// The tools that end every call by themselves at a deadline the tool
/// enforces: Monitor takes a `timeout_ms` (default five minutes, capped at
/// thirty) and kills the script at it. A loop in such a call cannot run
/// forever, which is what a rule asking for a bound on a loop is about
/// (`bounds_a_loop`).
const DEADLINE_TOOLS: &[&str] = &["Monitor"];

/// Every simple command a tool call's `command` runs (`segments`, in the
/// dialect of its tool), each marked `bounded` when the tool enforces a
/// deadline (`DEADLINE_TOOLS`). The one cut every reader of a call uses.
pub fn call_segments(tool_name: &str, command: &str) -> Vec<Segment> {
    let mut segments = segments(command, dialect_for(tool_name));
    if DEADLINE_TOOLS.contains(&tool_name) {
        segments.iter_mut().for_each(|s| s.bounded = true);
    }
    segments
}

/// One `>`/`>>` redirection of a segment (5d): the file it writes, whether it
/// appends, and whether a real command in the segment produces what is written
/// (a bare `> f` or `: > f` produces nothing and so empties the file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub target: String,
    pub append: bool,
    pub producer: bool,
}

/// One simple command of a call - see this module's doc comment.
#[derive(Debug, Clone)]
pub struct Segment {
    /// The simple command's words, quotes removed, as typed. Redirect targets
    /// are not words (they are in `redirects`).
    pub words: Vec<String>,
    /// The same words with shell syntax taken off the front (see this module's
    /// doc comment, "THE HEAD").
    pub head: Vec<String>,
    /// The program the head runs: its first word with the directory dropped,
    /// lowercased, `.exe` kept - what an anchor written with `.exe` is compared
    /// with.
    pub program: String,
    /// This simple command's own text exactly as typed (quotes kept).
    pub raw: String,
    /// The text a literal or an inner trigger is looked for in: the command
    /// text first (the pipeline, or the whole loop), then the heredoc bodies it
    /// feeds and the last `cd` before it, one per line.
    pub unit: String,
    /// Where the command text ends in `unit` (a byte offset): what a refusal
    /// quotes when the literal sits there, rather than a heredoc or a `cd`.
    pub command_len: usize,
    /// The unit's words with quotes removed, joined by single spaces.
    pub unit_words: String,
    /// Only on a tool call's pseudo-segment (`tool_segment_with_fields`): one
    /// `key=value` token per top-level scalar input field, one per line. Read
    /// only for a literal that is itself a `field_token`; empty otherwise.
    pub fields: String,
    /// Only on a tool call's pseudo-segment: every top-level input field with
    /// the values it holds (`input_fields`). Read only by a `requires`
    /// exemption (`exempt_call`); empty otherwise.
    pub input: Vec<(String, InputField)>,
    /// The directory this segment certainly runs in, as the call wrote it,
    /// when an earlier `cd`/`pushd`/`Set-Location` on the line that certainly
    /// took effect says so (see this module's doc comment, "THE FOLDER";
    /// chained: a relative one is joined onto the one before it), or the
    /// repository its own `git -C`, `--git-dir` or `GIT_DIR=` names (never a
    /// `--work-tree`, which names no repository). `None`: the session's own
    /// working directory. The text may still hold a `$`, a `~` or a `-`,
    /// which no reader can resolve. Shared with every segment in the same
    /// folder, never copied.
    pub dir: Option<Arc<str>>,
    /// The directory as if every earlier `cd` on the line that can take
    /// effect here did - the same as `dir` unless one of them is not certain
    /// to have run. A file write is judged in both.
    pub any_cd_dir: Option<Arc<str>>,
    /// How many wrappers deep this segment sits (0 = typed at top level).
    pub depth: usize,
    /// Reached through `ssh`: it runs on another machine, so a file it names
    /// is not a local file and its folder says nothing about a local project.
    pub remote: bool,
    /// The `>`/`>>` redirections of this segment.
    pub redirects: Vec<Redirect>,
    /// The whole call read flat (`flat_segment`), added because its structure
    /// could not be read in full: an anchor reaches it wherever its words
    /// stand. Never read for a file write.
    pub flat: bool,
    /// The one pseudo-segment of a tool call that carries no command
    /// (`tool_segment`): its only word is the tool's own name. An anchor
    /// reaches it only when it is spelled exactly as that name
    /// (`rest_after_parsed`), and a shell program never is one.
    pub tool: bool,
    /// The call this segment belongs to ends by itself at a deadline the tool
    /// enforces (`DEADLINE_TOOLS`), so a loop in it cannot run forever.
    pub bounded: bool,
    /// The segment certainly runs, in this very shell, so what it sets
    /// (`NAME=value`, `export`, `$env:NAME=`) holds for every later segment:
    /// the first command of its and-or list, outside any group, not part of a
    /// pipeline and not sent to the background. See `env_before`.
    pub certain: bool,
    /// Set only when a read-only search (`grep`, `rg`, `findstr`, `Select-String`,
    /// `git log --grep`) sits in this segment's unit: the same unit, words and head with the
    /// search PATTERN left out. A forbidden literal is looked for here instead, because a
    /// pattern only names what to look for (`grep -ci 'co-authored'`) and writes nothing. See
    /// `literal_site`.
    pub masked: Option<Box<Masked>>,
}

/// A segment's unit, unit words and head with the search patterns of its read-only searches
/// left out (`Segment::masked`).
#[derive(Debug, Clone)]
pub struct Masked {
    pub unit: String,
    pub command_len: usize,
    pub unit_words: String,
    pub head: Vec<String>,
}

impl Segment {
    /// The head joined by single spaces: the call as an anchor sees it.
    pub fn head_text(&self) -> String {
        self.head.join(" ")
    }
}

/// How many wrappers deep `segments` descends before it stops.
pub const MAX_DEPTH: usize = 8;

/// How many `$(`, `<(` or `>(` deep the scanner follows a nested command to
/// find where it closes, before it stops.
pub const MAX_NEST: usize = 64;

/// The longest folder text a `cd` chain is followed to. A longer one becomes
/// `TOO_LONG_DIR`, which holds a `$` and so resolves to no folder at all.
pub const MAX_DIR_TEXT: usize = 1024;
pub(crate) const TOO_LONG_DIR: &str = "$TOO_LONG_DIR";
