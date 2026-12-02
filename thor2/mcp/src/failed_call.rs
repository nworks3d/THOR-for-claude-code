/// Whether a tool's answer is a refusal: the write gate's `REFUSED: ...` and the
/// retract tool's `refused: ...`. Such an answer is a failed call, and the client
/// is told so (`isError`), so one that looks only at that flag never reads a
/// refusal as a success. Nothing in THOR reads that flag back as a reason to
/// doubt a write: `serve::attest` and the copy attestation look for a result that
/// is NOT an error and names `event seq N` (or a queued capture), and a refusal
/// holds neither.
pub fn is_refusal_text(text: &str) -> bool {
    text.starts_with("REFUSED") || text.starts_with("refused:")
}

tokio::task_local! {
    /// Set by `blocking` when the tool's own work answered with an error: an argument that
    /// cannot be used, an id that does not exist, a mark that is not taken. Every such answer
    /// is flagged, not only one that opens with the word REFUSED, so "invalid 'kind'", "cannot
    /// revise" and a mark that was not recorded reach the client as failed calls.
    pub(crate) static CALL_FAILED: std::cell::Cell<bool>;
}

/// `result` with `isError` set when its first text is a refusal, or the tool's work failed.
pub(crate) fn flag_a_refusal(mut result: rmcp::model::CallToolResult, failed: bool) -> rmcp::model::CallToolResult {
    let refused = result.content.first().and_then(|c| c.as_text()).is_some_and(|t| is_refusal_text(&t.text));
    if refused || failed {
        result.is_error = Some(true);
    }
    result
}
