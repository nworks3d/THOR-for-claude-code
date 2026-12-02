pub(crate) const LINEAGE_ID: &str = "mcp";

pub(crate) const ACTOR: &str = "mcp";

/// The session column of a write when this server knows no Claude Code
/// session (a drain replaying a replica's queue, an in-process test). A
/// server Claude Code starts writes under its session hint instead.
pub(crate) const NO_SESSION: &str = "mcp";

/// What a write call brings for its `att` stamp: the call's
/// `_meta`, its raw arguments, the THOR tool, and the server's session hint
/// (`CLAUDE_CODE_SESSION_ID`, fixed when the server started).
pub(crate) struct Stamp {
    pub(crate) meta: serde_json::Map<String, serde_json::Value>,
    pub(crate) raw: serde_json::Value,
    pub(crate) tool: &'static str,
    pub(crate) session: Option<String>,
}

impl Stamp {
    /// The stamp itself: `serve::attest::att_for_call`, which reads the
    /// session's transcripts - so it runs inside the blocking closure.
    pub(crate) fn att(&self) -> model::store::Att {
        serve::attest::att_for_call(
            &self.meta,
            self.session.as_deref(),
            &self.raw,
            self.tool,
            serve::claude_dirs::projects_dir().as_deref(),
        )
    }

    /// The session column the write lands under: the hint, else `NO_SESSION`.
    pub(crate) fn column(&self) -> &str {
        self.session.as_deref().unwrap_or(NO_SESSION)
    }
}
