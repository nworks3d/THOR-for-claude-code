//! RED and GREEN for the door. RED = the real guard must refuse; GREEN = it
//! must let the call through.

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

/// Whether the real guard refuses `cmd`, read in `d`, under a forbidden rule.
fn fb_in(anchors: &[&str], lits: &[&str], cmd: &str, d: Dialect) -> bool {
    let items = rule(anchors, Check::Forbidden { literals: s(lits) });
    let segs = segments(cmd, d);
    absent_guard::find_command_violation_in(&items, &segs, None, Some(empty_root())).is_some()
}

fn fb(anchors: &[&str], lits: &[&str], cmd: &str) -> bool {
    fb_in(anchors, lits, cmd, Dialect::Sh)
}

fn fb_ps(anchors: &[&str], lits: &[&str], cmd: &str) -> bool {
    fb_in(anchors, lits, cmd, Dialect::PowerShell)
}

/// Whether the real guard refuses `cmd` under a requires rule, the call's
/// content being the command itself (a Bash call's only input value).
fn rq(anchors: &[&str], when: &str, req: &[&str], cmd: &str) -> bool {
    let items = rule(anchors, Check::Requires { when: when.to_string(), required: s(req), exempt: Vec::new() });
    absent_guard::find_requires_violation(&items, "Bash", Some(cmd), cmd).is_some()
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
