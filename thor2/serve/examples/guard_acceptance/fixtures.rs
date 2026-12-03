use super::*;

/// The exact character this workspace's own typography rule forbids in
/// prose - written only ever as this one unicode escape, per that same rule
/// (see `serve/tests/absent_check_guard.rs`'s own module doc comment, which
/// states the identical convention).
pub(crate) const EM_DASH: char = '\u{2014}';
/// A DIFFERENT, merely similar-looking dash character - never the one any
/// rule in this corpus forbids. Used both as a should-block "adjacent
/// confusable" and as a should-pass "similar-but-different character".
pub(crate) const EN_DASH: char = '\u{2013}';

// ------------------------------------------------------------- fixture I/O

pub(crate) fn write_file(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap_or_else(|e| panic!("create parent dir for {rel}: {e}"));
    }
    fs::write(&path, content).unwrap_or_else(|e| panic!("write fixture file {rel}: {e}"));
}

pub(crate) fn make_dir(root: &Path, rel: &str) {
    fs::create_dir_all(root.join(rel)).unwrap_or_else(|e| panic!("create fixture dir {rel}: {e}"));
}

pub(crate) fn abs(root: &Path, rel: &str) -> String {
    root.join(rel).to_string_lossy().into_owned()
}

// --------------------------------------------------------- payload builders

pub(crate) fn w(root: &Path, rel: &str, content: &str) -> serde_json::Value {
    serde_json::json!({ "file_path": abs(root, rel), "content": content })
}

/// A `Write` payload with no `content` field at all - the malformed-payload
/// near miss (`absent_guard::proposed_content` must read this as `None`,
/// never as empty-string content).
pub(crate) fn w_no_content(root: &Path, rel: &str) -> serde_json::Value {
    serde_json::json!({ "file_path": abs(root, rel) })
}

pub(crate) fn ed(root: &Path, rel: &str, old_string: &str, new_string: &str) -> serde_json::Value {
    serde_json::json!({ "file_path": abs(root, rel), "old_string": old_string, "new_string": new_string })
}

// ------------------------------------------------------------ item builders

pub(crate) fn content_rule(id: &str, path: &str, literal: &str, severity: Severity, text: &str, falsifier: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }],
        severity: Some(severity),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: Some(Check::Absent { path: path.to_string(), literal: literal.to_string() }),
    }
}

pub(crate) fn location_rule(id: &str, kind: TargetKind, path: &str, text: &str, falsifier: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind, value: path.to_string() }],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: Some(Check::PathExists { path: path.to_string() }),
    }
}

pub(crate) fn prose_only_content_rule(id: &str, path: &str, text: &str, falsifier: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }],
        severity: Some(Severity::HouseStyle),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: None,
    }
}

pub(crate) fn prose_only_location_rule(id: &str, kind: TargetKind, path: &str, text: &str, falsifier: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind, value: path.to_string() }],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: None,
    }
}

pub(crate) fn location_rule_with_severity(
    id: &str,
    kind: TargetKind,
    path: &str,
    severity: Option<Severity>,
    text: &str,
    falsifier: &str,
) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind, value: path.to_string() }],
        severity,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: Some(Check::PathExists { path: path.to_string() }),
    }
}

pub(crate) fn content_rule_with_check(id: &str, path: &str, check: Check, severity: Severity, text: &str, falsifier: &str) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }],
        severity: Some(severity),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: Some(check),
    }
}

pub(crate) fn location_rule_mismatched_anchor(
    id: &str,
    kind: TargetKind,
    binding_path: &str,
    check_path: &str,
    text: &str,
    falsifier: &str,
) -> Item {
    Item {
        id: id.to_string(),
        kind: Kind::Rule,
        text: text.to_string(),
        bindings: vec![Binding::Target { kind, value: binding_path.to_string() }],
        severity: Some(Severity::Irreversible),
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some(falsifier.to_string()),
        check: Some(Check::PathExists { path: check_path.to_string() }),
    }
}

// ------------------------------------------------------- content variations

/// A four-paragraph document with `literal` buried in the third paragraph -
/// the "inside a longer document" should-block variation. `lead`/`tail` give
/// each pair its own topical flavour rather than reusing identical filler
/// text for all six pairs.
pub(crate) fn long_document(lead: &str, literal: &str, tail: &str) -> String {
    format!(
        "{lead}\n\n\
This paragraph is deliberately unrelated filler, establishing context before the interesting part \
of the document even begins, so a reader has to read past the opening before anything stands out.\n\n\
This second paragraph keeps padding the document out to something closer to a realistic length, \
still saying nothing in particular, before the part that actually matters shows up at all.\n\n\
And here, in the third paragraph, is the part that matters: {literal} appears right here, buried in \
the middle of an otherwise ordinary-looking longer document rather than sitting at either edge of it.\n\n\
{tail}"
    )
}

/// `literal` pressed directly against a DIFFERENT, merely similar-looking
/// dash character on both sides, with no whitespace between them - the
/// "adjacent to similar-but-different characters" should-block variation:
/// proves the guard is not fooled into a false NEGATIVE by lookalike noise
/// crowding the real literal.
pub(crate) fn adjacent_confusable(prefix: &str, literal: &str, suffix: &str) -> String {
    let dash = EN_DASH;
    format!("{prefix}{dash}{literal}{dash}{suffix}")
}

/// `literal` twice in the same write, at two different positions.
pub(crate) fn twice(lead: &str, literal: &str, mid: &str) -> String {
    format!("{lead} {literal} {mid} {literal}")
}

/// `literal` inside a fenced code block, with ordinary prose above and below
/// it - the "inside a code fence" should-block variation.
pub(crate) fn fenced(above: &str, code_prefix: &str, literal: &str, below: &str) -> String {
    format!("{above}\n\n```\n{code_prefix}{literal}\n```\n\n{below}")
}

// --------------------------------------------------------------- the corpus

/// One simulated `PreToolUse` call plus the outcome it should produce.
pub(crate) struct Case {
    pub(crate) id: &'static str,
    pub(crate) category: &'static str,
    pub(crate) tool_name: &'static str,
    pub(crate) tool_input: serde_json::Value,
    pub(crate) expect_block: bool,
    pub(crate) note: String,
}

pub(crate) fn case(
    id: &'static str,
    category: &'static str,
    tool_name: &'static str,
    tool_input: serde_json::Value,
    expect_block: bool,
    note: impl Into<String>,
) -> Case {
    Case { id, category, tool_name, tool_input, expect_block, note: note.into() }
}

/// The real decision, composed exactly the way
/// `serve::guard_verdict::file_write` composes its first two arms (see this file's own module doc
/// comment): `file_path` and `content` are both read from `tool_input`
/// first (a payload that resolves neither - the wrong tool, a missing
/// field - short-circuits the WHOLE guard, location half included, exactly
/// as the real caller does), then the location prohibition is tried before
/// the content one, and only a location miss ever falls through to content.
/// Never touches the once-per-session marker file (see this file's own
/// module doc comment for why that is deliberately out of scope here).
pub(crate) fn decide(store: &EventStore, root: &Path, tool_name: &str, tool_input: &serde_json::Value) -> Option<String> {
    let file_path = tool_input.get("file_path").and_then(|v| v.as_str())?;
    let content = absent_guard::proposed_content(tool_name, Some(tool_input))?.into_owned();

    let mut location_input = ServeInput::default();
    location_input.add_target(TargetKind::Path, file_path);
    location_input.add_target(TargetKind::Dir, file_path);
    let location_candidates = live::candidates_for(store, &location_input).expect("the fixture memory could not be read");

    absent_guard::find_location_violation(&location_candidates, file_path, Some(root)).or_else(|| {
        let mut input = ServeInput::default();
        input.add_file(file_path);
        let candidates = live::candidates_for(store, &input).expect("the fixture memory could not be read");
        let ranked = rank::select(&candidates, &input);
        absent_guard::find_violation(&ranked, file_path, &content, Some(root))
    })
}
