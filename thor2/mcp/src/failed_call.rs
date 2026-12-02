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
    /// Set (by `failed`) when the tool's own work answered with an error: an argument that
    /// cannot be used, an id that does not exist, a mark that is not taken, a write that was
    /// not saved. Every such answer is flagged, not only one that opens with the word REFUSED,
    /// so "invalid 'kind'", "cannot revise" and a mark that was not recorded reach the client
    /// as failed calls.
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

/// Marks the running tool call as failed (`isError` on the wire) and hands the text back, so a
/// handler can end with `return failed(text)`. Outside a call (a drain replaying a capture, a test
/// that scopes none) nothing is marked.
pub(crate) fn failed(text: String) -> String {
    let _ = CALL_FAILED.try_with(|flag| flag.set(true));
    text
}

/// Runs blocking work off the async runtime and turns its outcome into the tool's reply: `Ok` is
/// the answer, `Err` is the text of a failed call (flagged, whatever word it opens with), and a
/// task that died is a failed call that says to check before writing again.
pub(crate) async fn off_runtime<F>(work: F) -> String
where
    F: FnOnce() -> Result<String, String> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(text)) => text,
        Ok(Err(text)) => failed(text),
        Err(join_err) => failed(format!(
            "error: an internal task failed ({join_err}); check with get or status before \
                retrying any write - do not assume it landed, and do not assume it did not"
        )),
    }
}
