use super::*;

/// The marker state, keyed by `session_id`, stored in `capture-owed.json`
/// beside the store. `prompt` is what C1 records - the raw prompt text, fed
/// to the judge at THIS turn's Stop. `tier`/`quote`/`rule_id`/`house_style`
/// are the AUTHORITATIVE, Stop-decided verdict: all `None`/empty until Stop
/// has actually classified this prompt (`decide_stop` fills them in on a
/// `Block`; a `Warn` or nothing at all clears the marker instead) - so a
/// marker freshly written by C1 always has `tier: None`.
///
/// `provisional_tier`/`provisional_quote`/`provisional_rule_id` are a SEPARATE,
/// cheaper signal: C1's own immediate rulebook match (`decide_capture`),
/// available from the moment the prompt is recorded, well before Stop has
/// judged anything. (see `capture`'s own doc comment and
/// `JUDGE-TRANSPORT.md`'s "C3 restored" section) specifically so C3 has
/// SOMETHING to act on within the same turn - but it may only ever WARN
/// (`sink_verdict`), never block: it is the same 11.4%-false-block-rate
/// rulebook, just consulted earlier.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Marker {
    #[serde(default)]
    pub prompt: String,
    pub seq_at_flag: i64,
    #[serde(default)]
    pub blocked_once: bool,
    #[serde(default)]
    pub tier: Option<Tier>,
    #[serde(default)]
    pub quote: String,
    #[serde(default)]
    pub rule_id: String,
    #[serde(default)]
    pub house_style: bool,
    #[serde(default)]
    pub provisional_tier: Option<Tier>,
    #[serde(default)]
    pub provisional_quote: String,
    #[serde(default)]
    pub provisional_rule_id: String,
    /// When the marker was written (unix seconds); `0` for one written before
    /// this was recorded, whose clock starts the next time the file is
    /// rewritten (`prune_markers`).
    #[serde(default)]
    pub flagged_unix: i64,
}

/// How long a session's marker is kept after its prompt was flagged: a session
/// that has not come back to its debt in this long never will
/// collect 19f: the file only grew, 64 sessions and 54 KB).
pub const MARKER_KEEP_SECS: i64 = 30 * 86_400;

/// Drops the markers older than `MARKER_KEEP_SECS` and starts the clock of the
/// ones written before it was recorded.
pub fn prune_markers(markers: &mut HashMap<String, Marker>, now_unix: i64) {
    markers.retain(|_, m| m.flagged_unix == 0 || now_unix - m.flagged_unix <= MARKER_KEEP_SECS);
    markers.values_mut().filter(|m| m.flagged_unix == 0).for_each(|m| m.flagged_unix = now_unix);
}

/// The fallback rulebook and the marker file both sit beside the store,
/// exactly like the Response Guard's own rulebook
/// (`respond::default_rulebook_path`) - a project directory could otherwise
/// plant one and inject verdicts.
pub fn default_rulebook_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "guard-capture-rulebook.json")
}

pub fn default_marker_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "capture-owed.json")
}

/// Parse the marker file. Malformed JSON (or a file that never existed)
/// yields an empty map - fail-open, same stance as everything else here: a
/// broken marker file means no session has anything owed, not an error.
pub fn read_markers(text: &str) -> HashMap<String, Marker> {
    serde_json::from_str(text).unwrap_or_default()
}

/// C1's write side (SPEC-ENFORCEMENT.md 2.1, corrected per
/// `JUDGE-TRANSPORT.md`: cheap and dumb about BLOCKING - the judge, not the
/// rulebook, decides whether turn end may be blocked, and there is no
/// rulebook prefilter gating whether a prompt gets recorded at all). Folds a
/// fresh marker for `session_id` into whatever the marker file already held
/// (parsed via `read_markers`, so a broken existing file is silently
/// replaced rather than refused) and returns the new file contents to write.
/// Runs unconditionally on every non-empty prompt. `rulebook_text` (the SAME
/// fallback rulebook `fallback_decision` reads at Stop) is matched here too,
/// via the ordinary, unforced `decide_capture` - its result is stored ONLY as
/// `provisional_tier`/`provisional_quote`/`provisional_rule_id`, restored
/// So C3 has a same-turn signal to WARN on (never block on - see
/// `sink_verdict`). The AUTHORITATIVE `tier` stays `None` here regardless -
/// that field is Stop's alone to fill in, via the judge. A later call for
/// the same session always REPLACES the earlier one.
pub fn flag_marker_text(
    existing_text: Option<&str>,
    session_id: &str,
    prompt: &str,
    seq_at_flag: i64,
    rulebook_text: Option<&str>,
) -> Option<String> {
    flag_marker_text_at(existing_text, session_id, prompt, seq_at_flag, rulebook_text, crate::time::now_unix())
}

/// `flag_marker_text` at a given time: the markers of sessions that came back to
/// nothing for `MARKER_KEEP_SECS` are dropped from the file it writes.
pub fn flag_marker_text_at(
    existing_text: Option<&str>,
    session_id: &str,
    prompt: &str,
    seq_at_flag: i64,
    rulebook_text: Option<&str>,
    now_unix: i64,
) -> Option<String> {
    let mut markers = existing_text.map(read_markers).unwrap_or_default();
    prune_markers(&mut markers, now_unix);
    let provisional = decide_capture(rulebook_text, prompt);
    markers.insert(
        session_id.to_string(),
        Marker {
            // Kept beside the store for up to 30 days: a secret typed in a prompt is blanked
            // first, as in THOR's other records of what was typed.
            prompt: crate::deliver::redact_secrets(prompt),
            seq_at_flag,
            blocked_once: false,
            tier: None,
            quote: String::new(),
            rule_id: String::new(),
            house_style: false,
            provisional_tier: provisional.as_ref().map(|d| d.tier),
            provisional_quote: provisional.as_ref().map(|d| d.quote.clone()).unwrap_or_default(),
            provisional_rule_id: provisional.as_ref().map(|d| d.rule_id.clone()).unwrap_or_default(),
            flagged_unix: now_unix,
        },
    );
    serde_json::to_string(&markers).ok()
}
