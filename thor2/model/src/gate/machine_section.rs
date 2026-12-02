use super::*;

// ------------------------------------ the two sections of an evaluation report
//
// A filed evaluation report is stored in two parts. THE MACHINE SECTION comes
// first: THOR writes it at the filing, from its event log alone
// (`crate::store::render_machine_section`), so what the report says was judged,
// settled and written behind the evaluation's back is what the log says, never
// what the session typed. Below it, after `AGENT_SECTION_BEGIN`, is the
// session's own text - its TLDR and remarks, which settle nothing. The shapes
// live here because the gate's own revise ground reads them: a revise of a
// filed report keeps its machine block byte for byte.

/// The revision of the code that renders the machine section. A rendering that
/// changes in any byte bumps it, and the header carries it so the filing
/// validator compares like with like: a section written by a tool server of
/// another revision is version skew, not an edit. A header with no revision
/// was written before this existed.
pub const MACHINE_RENDERER_REV: u32 = 12;

/// The revision of how an evaluation report is FILED and CHECKED: the filing gate's
/// grounds, the frozen lists a start record carries, the attestation records a Stop
/// writes (`Att`, the verifications, the note reads) and the checker that re-reads a
/// filing from them. A tool server of one build and a checker of another file and
/// count reports for each other as long as BOTH this number and
/// `MACHINE_RENDERER_REV` are equal (`serve::eval_filing::checker_skew_refusal`);
/// a small fix install that changes neither blocks nobody's evaluation. BUMP IT with
/// any change a filed report depends on that the machine section does not show: a new
/// ground in `check_evaluation_report_filing`, a new field in `Frozen` the gate holds
/// a report to, a changed attestation record. An older program prints none and is
/// not refused on it (`serve::filing_in`).
pub const FILING_FORMAT_REV: u32 = 1;

/// The machine section's first line, with `<N>` (the log position the
/// evaluation started at), `<F>` (the log position it was filed at) and `<R>`
/// (`MACHINE_RENDERER_REV`) still to fill in (`machine_section_begin`).
pub const MACHINE_SECTION_BEGIN: &str =
    "=== MACHINE SECTION: derived from the log, seq <N> to <F>; renderer <R>; it cannot be edited ===";

/// How the machine section's first line begins, up to `<N>`.
pub const MACHINE_SECTION_PREFIX: &str = "=== MACHINE SECTION: derived from the log, seq ";

/// The words no agent text may carry: the start of the machine section's
/// header, however the rest of the line is spelled.
pub const MACHINE_SECTION_MARK: &str = "=== MACHINE SECTION";

/// The line the session's own text follows.
pub const AGENT_SECTION_BEGIN: &str = "=== TLDR AND REMARKS: written by the evaluating session; they settle nothing ===";

/// The machine section's first line for an evaluation started at log position
/// `n` and filed at log position `f`.
pub fn machine_section_begin(n: i64, f: i64) -> String {
    MACHINE_SECTION_BEGIN
        .replace("<N>", &n.to_string())
        .replace("<F>", &f.to_string())
        .replace("<R>", &MACHINE_RENDERER_REV.to_string())
}

/// The renderer revision a machine block's first line names, or `None` for a
/// block written before the header carried one.
pub fn machine_renderer_of(text: &str) -> Option<u32> {
    let line = machine_block(text)?.lines().next()?;
    let (_, rest) = line.strip_prefix(MACHINE_SECTION_PREFIX)?.split_once(';')?;
    rest.trim().strip_prefix("renderer ")?.split(';').next()?.trim().parse().ok()
}

/// The machine block of a stored evaluation report: everything from its first
/// byte up to and including the `AGENT_SECTION_BEGIN` line and its newline.
/// `None` for a text that does not open with the machine section (a report
/// filed has none).
pub fn machine_block(text: &str) -> Option<&str> {
    if !text.starts_with(MACHINE_SECTION_PREFIX) {
        return None;
    }
    let end = format!("\n\n{AGENT_SECTION_BEGIN}\n");
    text.find(&end).map(|at| &text[..at + end.len()])
}

/// The session's own part of a stored evaluation report: what follows its
/// machine block, or the whole text when it has none.
pub fn agent_section(text: &str) -> &str {
    machine_block(text).map_or(text, |block| &text[block.len()..])
}

/// The log positions a machine block's first line names: (N, F).
pub fn machine_section_range(text: &str) -> Option<(i64, i64)> {
    let line = machine_block(text)?.lines().next()?;
    let (n, rest) = line.strip_prefix(MACHINE_SECTION_PREFIX)?.split_once(" to ")?;
    let (f, _) = rest.split_once(';')?;
    Some((n.trim().parse().ok()?, f.trim().parse().ok()?))
}

/// Whether `text` carries one of the two section headers - which only THOR
/// writes.
pub fn names_a_section_header(text: &str) -> bool {
    text.contains(MACHINE_SECTION_MARK) || text.contains(AGENT_SECTION_BEGIN)
}

/// Whether `item` is an evaluation report: a Report carrying
/// `crate::store::EVALUATION_REPORT_TAG`.
pub fn is_evaluation_report(item: &Item) -> bool {
    item.kind == Kind::Report && item.tags.iter().any(|t| t == crate::store::EVALUATION_REPORT_TAG)
}

/// Whether this revise FILES an evaluation report for a project it was not
/// filed for before: the tag is newly added, OR a report that already
/// carried it is moved to a different project.
///
/// THE HOLE THE SECOND HALF CLOSES. The filing gate ran only
/// when the tag was newly added, so an evaluation report already filed for
/// ANOTHER project, revised onto this one, counted as this project's report
/// without a single condition ever being checked here - measured on a copy
/// of a real store: an old report of one project re-scoped to another went
/// straight through. A move is a filing for the project it lands in.
pub fn newly_filed_as_evaluation(existing: &Item, updated: &Item) -> bool {
    is_evaluation_report(updated)
        && (!is_evaluation_report(existing) || !same_project_or_respelled(existing.project.as_deref(), updated.project.as_deref()))
}

/// The same project, or one name written two ways (`checkout::same_project_name`:
/// case, spaces and hyphens). Moving a report between two spellings of one
/// project is a correction of its scope, not a filing for another project.
fn same_project_or_respelled(a: Option<&str>, b: Option<&str>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a == b || crate::checkout::same_project_name(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// What a revise that changes a filed report's machine section is told.
pub const MACHINE_SECTION_REFUSAL: &str = "the machine section of an evaluation report cannot be edited; revise only the TLDR \
                                           and remarks below it";

/// THE MACHINE-SECTION GROUND: a revise of an evaluation report
/// that carries a machine block keeps that block byte for byte, and what it
/// writes below it carries no section header. A revise that FILES the report
/// (`newly_filed_as_evaluation`) is the store's own filing path, which writes
/// a fresh machine section itself.
pub(crate) fn check_machine_section_kept(existing: &Item, updated: &Item) -> Result<(), Refusal> {
    if !is_evaluation_report(existing) || newly_filed_as_evaluation(existing, updated) {
        return Ok(());
    }
    let fix = format!(
        "leave everything from the first line down to and including the line '{AGENT_SECTION_BEGIN}' exactly as it is, and \
         change only what follows that line: pass `append` to add a remark, `replace_from`/`replace_to` for words below \
         that line, or `text` holding only your own new TLDR and remarks (THOR keeps its section above them)"
    );
    let kept = machine_block(&existing.text);
    if machine_block(&updated.text) != kept {
        return Err(Refusal::new(MACHINE_SECTION_REFUSAL, fix));
    }
    if kept.is_some() && names_a_section_header(agent_section(&updated.text)) {
        return Err(Refusal::new(MACHINE_SECTION_REFUSAL, fix));
    }
    if kept.is_none() && names_a_section_header(&updated.text) && !names_a_section_header(&existing.text) {
        return Err(Refusal::new(
            "only THOR writes the machine section of an evaluation report, and this report was filed without one",
            format!(
                "drop the lines beginning '{MACHINE_SECTION_MARK}' and '=== TLDR AND REMARKS' from the text - a header typed \
                 by hand settles nothing"
            ),
        ));
    }
    Ok(())
}
