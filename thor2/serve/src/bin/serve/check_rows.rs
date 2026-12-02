use super::*;

// --------------------------------------------- prohibition/advice JSON rows
//
// The one place `absent_guard::Verdict` (data only - "no rendering, no I/O",
// per that module's own doctrine) turns into the documented wire shape:
// `Command::Check`'s own doc comment (read by `--help`) names the exact six
// keys below. `check --json`, `why --json` and `hook`'s own `verdicts`
// sibling field all build their rows through this ONE function, so the
// three can never quietly disagree about what a prohibition looks like on
// the wire.

/// One item's row in the `--json` shape `check`/`why` document in their own
/// `--help` text, and the exact shape `hook`'s own `verdicts` field carries
/// too. `kind`/`severity` are the real `model::item` enums, not hand-rolled
/// strings - both already serialise snake_case (`Kind`/`Severity`'s own
/// `#[serde(rename_all = "snake_case")]`), so "house_style" comes out right
/// without this file re-deciding how to spell it. `matched_literal` is
/// `None` for advice and skipped entirely by serde rather than written as
/// `null` - "present only for a prohibition" means the KEY is absent, not
/// merely empty (see `json_rows_carry_exactly_the_documented_keys` below).
///
/// `shown` (added alongside the fix that makes every row build from `served.
/// all`, never only `served.selection.shown` - see `check_rows`'s own doc
/// comment below) is a PLAIN ADDITION, never a rename or removal: an existing
/// reader that only ever looked at the six keys this row carries sees
/// them completely unchanged, plus one more it can ignore. That is what makes
/// this safe to add without a version bump - see this file's own
/// `json_rows_carry_exactly_the_documented_keys` test for the exact key set,
/// now seven.
#[derive(Debug, serde::Serialize)]
pub(crate) struct CheckRow {
    pub(crate) id: String,
    pub(crate) kind: model::item::Kind,
    pub(crate) severity: Option<model::item::Severity>,
    pub(crate) verdict: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) matched_literal: Option<String>,
    pub(crate) text: String,
    pub(crate) shown: bool,
}

/// `absent_guard::classify_moment` run over EVERY item that applies - `all`,
/// never only the ones the context block actually shows - translated into
/// the documented `CheckRow` shape and marked with whether each one is among
/// `shown_ids`. The one function `check --json`, `why --json` and `hook`'s
/// own `verdicts` field all build on, so none of them can drift from what
/// the classifier itself decided, or from each other about which items it
/// ever even asks the question of.
///
/// Why: Before this, `check --json` and `hook`'s own
/// `verdicts` built their rows from `served.selection.shown` alone - at most
/// `model::item::MAX_ITEMS` (4) rows, the same cap the injected context
/// block itself is held to. A rule that really would refuse the very command
/// being asked about, but that lost the four slots to heavier items, was
/// therefore invisible to anyone reading `--json` or the hook's `verdicts` -
/// including any program that reads exactly those two doors and nothing
/// else. `why --json` already read
/// `served.all` (see this binary's own `--help` text on `TargetArgs::json`,
/// before this change: "`check` emits one row per item the block would
/// actually show; `why` emits one row per item that applies at all, shown or
/// withheld"), so the fix is not a new capability, only bringing `check` and
/// `hook` up to the standard `why` already held itself to - by having every
/// caller build rows from the same full list `why` always used, with `shown`
/// now saying, per row, which half of `why`'s own distinction it falls on.
pub(crate) fn check_rows(all: &[RankedItem], shown_ids: &std::collections::HashSet<&str>, command: &str, content: Option<&str>) -> Vec<CheckRow> {
    let verdicts = absent_guard::classify_moment(all, command, content);
    all.iter()
        .zip(verdicts)
        .map(|(r, (id, verdict))| {
            debug_assert_eq!(r.id, id, "classify_moment must return one verdict per item, in all's own order");
            let (verdict, matched_literal) = match verdict {
                // A fact reached only through a script is an inference: it is
                // advice, never read as the basis of a refusal.
                _ if r.via.is_some() => ("advice", None),
                absent_guard::Verdict::Prohibition { literal } => ("prohibition", Some(literal)),
                absent_guard::Verdict::Advice => ("advice", None),
            };
            let shown = shown_ids.contains(id.as_str());
            CheckRow { id, kind: r.item.kind, severity: r.item.severity, verdict, matched_literal, text: r.item.text.clone(), shown }
        })
        .collect()
}

/// `check --json`/`why --json`'s only I/O: a JSON array on stdout and
/// nothing else - no prose, no trailing prompt, never mixed with anything
/// else this process might otherwise have printed on that path (see
/// `cmd_check`/`cmd_why`, which return immediately after calling this).
/// Serialisation over `rows` (plain owned strings/enums, nothing that can
/// fail to serialise in practice) is not expected to ever error, but this
/// still degrades to printing `[]` rather than nothing at all or a partial
/// line, so the one promise this function makes - stdout is always a single
/// valid JSON array - holds even in that should-not-happen case.
pub(crate) fn print_json_rows(rows: &[CheckRow]) {
    match serde_json::to_string(rows) {
        Ok(json) => println!("{json}"),
        Err(_) => println!("[]"),
    }
}
