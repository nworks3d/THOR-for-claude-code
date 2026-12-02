use super::*;

/// Confidence tier for a capture decision, whichever side decided it (the
/// judge, or - only ever at `Warn` - the fallback rulebook).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Unambiguous normative statement - may reach a real BLOCK at Stop.
    /// Only ever produced by the judge; the fallback never returns this (see
    /// `fallback_decision`).
    Block,
    /// A weaker signal - may only ever WARN in spirit; never blocks turn end
    /// (see `decide_stop`).
    Warn,
}

impl Tier {
    pub(crate) fn from_str(s: &str) -> Option<Self> {
        match s {
            "block" => Some(Tier::Block),
            "warn" => Some(Tier::Warn),
            _ => None,
        }
    }
}

/// Which of the three Stop-time decision makers is live (OPTION4-IMPLEMENTATION.md).
/// Selection is explicit and inspectable by design: a person can find out
/// which mode governs a deployment by reading one small JSON file
/// (`guard-capture-mode.json`, see `default_mode_config_path`/
/// `parse_mode_config`) rather than having to infer it from code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    /// The external judge model decides (this file's own doc comment, and
    /// `judge`'s) - measured 100%/0% catch/false-block on a frozen hold-out,
    /// but costs several seconds and real money per call.
    Judge,
    /// No external process: the assistant already in the loop judges its own
    /// obligation, once, at Stop. The new DEFAULT whenever no judge is
    /// actually configured (`resolve_capture_mode`) - see
    /// `decide_self_adjudicate` and `SELF_ADJUDICATE_MESSAGE`.
    SelfAdjudicate,
    /// The capture guard's Stop and PreToolUse blocking are both fully
    /// disabled - a kill switch. Reachable ONLY through an explicit
    /// `guard-capture-mode.json`; nothing else can ever produce this value
    /// (see `resolve_capture_mode`).
    Off,
}

/// Parse `guard-capture-mode.json`'s one key: `{"mode": "judge"|"self"|"off"}`.
/// Missing file, malformed JSON, a missing `mode` key, or any value other
/// than the three recognized ones all yield `None` - fail-open, same stance
/// as every other config parser in this workspace: an unusable mode config is
/// never an error, it just means "no explicit choice was made here" and the
/// caller (`resolve_capture_mode`) falls through to its own default logic.
pub fn parse_mode_config(text: &str) -> Option<CaptureMode> {
    let v: Value = serde_json::from_str(text).ok()?;
    let mode = v.get("mode").and_then(|m| m.as_str())?.trim().to_ascii_lowercase();
    match mode.as_str() {
        "judge" => Some(CaptureMode::Judge),
        "self" => Some(CaptureMode::SelfAdjudicate),
        "off" => Some(CaptureMode::Off),
        _ => None,
    }
}

/// The mode config sits beside the store, same stance as every other
/// per-deployment config file here (`default_rulebook_path`,
/// `judge::default_judge_config_path`): a project directory could otherwise
/// plant one and silently flip the guard's mode for every session in it.
pub fn default_mode_config_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "guard-capture-mode.json")
}

/// The pure mode-selection rule (I/O - reading the two config files this
/// depends on - lives in `serve/src/bin/serve/capture_hooks.rs::load_capture_mode`, so this
/// decision itself is unit-tested without spawning anything):
///
/// 1. An explicit, parseable `mode_config_text` always wins outright - this
///    is the ONLY way `Off` is ever reached, and the only way `Judge` or
///    `SelfAdjudicate` can be FORCED even when the other signal below would
///    suggest differently (e.g. forcing `self` even though a judge is
///    configured, for a side-by-side comparison).
/// 2. Otherwise (no mode config file, or it fails to parse): `Judge` when a
///    real, usable judge is configured (`judge_configured` - preserves every
///    deployment that only ever wrote `guard-judge-config.json` and never
///    knew mode selection existed at all), else `SelfAdjudicate` - the new
///    default now that the judge transport's own measured cost rules it out
///    as an always-on choice (see this file's own doc comment).
pub fn resolve_capture_mode(mode_config_text: Option<&str>, judge_configured: bool) -> CaptureMode {
    if let Some(mode) = mode_config_text.and_then(parse_mode_config) {
        return mode;
    }
    if judge_configured {
        CaptureMode::Judge
    } else {
        CaptureMode::SelfAdjudicate
    }
}
