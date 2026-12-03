//! RED and GREEN for the door: RED = the real guard must refuse; GREEN = it
//! must let the call through. Where a case says what the matcher before this
//! module did, that is read off `head`, a frozen copy of that matcher.

use super::*;
use crate::absent_guard;
use crate::live::LiveItem;
use model::item::{Binding, Check, Item, Kind, TargetKind};

mod compound;
mod boundaries;
mod scanner;
mod directories;
mod powershell;
mod requires_answers;
mod exemptions;

/// The matcher before segments and token boundaries, copied verbatim: the
/// anchor against the first words of the whole line, the literal anywhere in
/// it, an inner trigger as whole words. Test-only: it pins what changed.
mod head {
    pub fn strip_invocation_wrapper(command: &str) -> String {
        let mut words: Vec<&str> = command.split_whitespace().collect();
        while let Some(first) = words.first() {
            if *first == "sudo" || (first.contains('=') && !first.starts_with('-')) {
                words.remove(0);
            } else {
                break;
            }
        }
        if let Some(first) = words.first_mut() {
            let base = first.rsplit(['/', '\\']).next().unwrap_or(first);
            *first = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(base);
        }
        words.join(" ")
    }

    pub fn command_anchor_matches(anchor: &str, command: &str) -> bool {
        let anchor_words: Vec<String> = anchor.split_whitespace().map(str::to_lowercase).collect();
        if anchor_words.is_empty() {
            return false;
        }
        let command_words: Vec<String> =
            command.split_whitespace().take(anchor_words.len()).map(str::to_lowercase).collect();
        command_words == anchor_words
    }

    pub fn command_anchor_names(anchor: &str, command: &str) -> bool {
        command_anchor_matches(anchor, command) || command_anchor_matches(anchor, &strip_invocation_wrapper(command))
    }

    pub fn contains_as_words(haystack: &str, needle: &str) -> bool {
        let needle = needle.trim();
        if needle.is_empty() {
            return false;
        }
        let joins = |c: char| c.is_alphanumeric() || "-_.".contains(c);
        haystack.match_indices(needle).any(|(at, _)| {
            let before = haystack[..at].chars().next_back();
            let after = haystack[at + needle.len()..].chars().next();
            let starts_clean = before.is_none_or(|c| !joins(c) || !needle.starts_with(joins));
            let ends_clean = after.is_none_or(|c| !joins(c) || !needle.ends_with(joins));
            starts_clean && ends_clean
        })
    }

    pub fn same_trigger_words(when: &str, binding: &str) -> bool {
        let when_words: Vec<String> = when.split_whitespace().map(str::to_lowercase).collect();
        !when_words.is_empty() && when_words == binding.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>()
    }

    pub fn forbidden_refuses(anchors: &[String], literals: &[String], command: &str) -> bool {
        let normalised = strip_invocation_wrapper(command);
        if !anchors.iter().any(|a| command_anchor_matches(a, command) || command_anchor_matches(a, &normalised)) {
            return false;
        }
        literals.iter().any(|l| command.contains(l.as_str()))
    }

    pub fn requires_refuses(anchors: &[String], when: &str, required: &[String], command: &str) -> bool {
        if !anchors.iter().any(|a| command_anchor_names(a, command)) {
            return false;
        }
        let inner = !anchors.iter().any(|a| same_trigger_words(when, a));
        if inner && !contains_as_words(command, when) {
            return false;
        }
        !required.iter().any(|r| command.contains(r.as_str()))
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn rule(anchors: &[&str], check: Check) -> Vec<LiveItem> {
    let item = Item {
        id: "door-rule".to_string(),
        kind: Kind::Rule,
        text: "a door fixture rule".to_string(),
        bindings: anchors.iter().map(|a| Binding::Target { kind: TargetKind::Command, value: a.to_string() }).collect(),
        severity: None,
        project: None,
        tags: vec![],
        expires: None,
        key: None,
        falsifier: Some("the fixture turns out wrong".to_string()),
        check: Some(check),
    };
    vec![LiveItem { id: item.id.clone(), item }]
}

/// An empty folder that stands for the checkout a call runs in, so no case
/// depends on the folder the test binary was started from.
fn empty_root() -> &'static std::path::Path {
    static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| tempfile::tempdir().expect("a temp folder")).path()
}

/// (HEAD today, the real guard now) for a forbidden rule, in `d`.
fn fb_in(anchors: &[&str], lits: &[&str], cmd: &str, d: Dialect) -> (bool, bool) {
    let items = rule(anchors, Check::Forbidden { literals: s(lits) });
    let segs = segments(cmd, d);
    let now = absent_guard::find_command_violation_in(&items, &segs, None, Some(empty_root())).is_some();
    (head::forbidden_refuses(&s(anchors), &s(lits), cmd), now)
}

fn fb(anchors: &[&str], lits: &[&str], cmd: &str) -> (bool, bool) {
    fb_in(anchors, lits, cmd, Dialect::Sh)
}

fn fb_ps(anchors: &[&str], lits: &[&str], cmd: &str) -> (bool, bool) {
    fb_in(anchors, lits, cmd, Dialect::PowerShell)
}

/// (HEAD today, the real guard now) for a requires rule, the call's content
/// being the command itself (a Bash call's only input value).
fn rq(anchors: &[&str], when: &str, req: &[&str], cmd: &str) -> (bool, bool) {
    let items = rule(anchors, Check::Requires { when: when.to_string(), required: s(req), exempt: Vec::new() });
    let now = absent_guard::find_requires_violation(&items, "Bash", Some(cmd), cmd).is_some();
    (head::requires_refuses(&s(anchors), when, &s(req), cmd), now)
}

const PROD: &[&str] = &["acme-prod node -e", "acme-prod node --input-type=module"];

const ATTR: &[&str] = &["Co-Authored-By", "Co-authored-by", "Generated with"];

/// The folder of a call's last `git push` segment, certain and as if every
/// `cd` took effect.
fn push_dirs(c: &str) -> (Option<String>, Option<String>) {
    push_dirs_in(c, Dialect::Sh)
}

/// The folder of a call's last `git push` segment in `d`, certain and as if
/// every `cd` took effect.
fn push_dirs_in(c: &str, d: Dialect) -> (Option<String>, Option<String>) {
    let segs = segments(c, d);
    let s = segs.iter().rev().find(|s| s.head_text().starts_with("git push")).expect("a git push segment");
    (s.dir.as_deref().map(str::to_string), s.any_cd_dir.as_deref().map(str::to_string))
}

/// Whether a requires rule on `Start-Process` refuses `cmd`, a PowerShell
/// call, for want of one of `req`.
fn ps_requires_refuses(req: &[&str], cmd: &str) -> bool {
    let items = rule(&["Start-Process"], Check::Requires { when: "Start-Process".to_string(), required: s(req), exempt: Vec::new() });
    absent_guard::find_requires_violation(&items, "PowerShell", Some(cmd), cmd).is_some()
}

fn ps_words(cmd: &str) -> Vec<String> {
    segments(cmd, Dialect::PowerShell).into_iter().map(|g| g.words.join(" ")).collect()
}

/// Whether a rule anchored to `install.exe` that requires `--db` refuses
/// `cmd`, a PowerShell call.
fn install_rule_refuses(cmd: &str) -> bool {
    let items = rule(&["install.exe"], Check::Requires { when: "install.exe".to_string(), required: s(&["--db"]), exempt: Vec::new() });
    absent_guard::find_requires_violation(&items, "PowerShell", Some(cmd), cmd).is_some()
}

/// Whether an Agent-tool rule that requires one of `req` refuses a brief.
fn agent_brief_refused(req: &[&str], brief: &str) -> bool {
    let items = rule(&["Agent"], Check::Requires { when: "Agent".to_string(), required: s(req), exempt: Vec::new() });
    absent_guard::find_requires_violation(&items, "Agent", None, brief).is_some()
}

fn tool_call_segment(input: serde_json::Value) -> Segment {
    let mut segment = tool_segment("mcp__zz__send_message", "x");
    segment.input = input_fields(&input);
    segment
}

fn own_address_only() -> Vec<String> {
    ["to=me@example.test", "cc=me@example.test", "bcc=me@example.test", "draftId="].map(str::to_string).to_vec()
}
