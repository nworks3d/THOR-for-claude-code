//! Trying a call through the hook's own pipeline: the calls the trial builds and whether the guard refuses them.

use super::*;

// ------------------------------------------------------------ the pipeline

/// One call THOR builds: what a reader is shown, the tool it is made as, and
/// the tool input.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Call {
    pub(crate) shown: String,
    pub(crate) tool: String,
    pub(crate) input: Value,
}

pub(crate) fn bash(command: &str) -> Call {
    Call { shown: command.to_string(), tool: "Bash".to_string(), input: json!({ "command": command }) }
}

/// A PowerShell call, shown with its tool so a reader tells it from a Bash one.
pub(crate) fn powershell(command: &str) -> Call {
    Call { shown: format!("PowerShell: {command}"), tool: "PowerShell".to_string(), input: json!({ "command": command }) }
}

/// A rule alone in a store of its own, tried through the hook's pipeline.
pub(crate) struct Alone {
    pub(crate) store: EventStore,
    pub(crate) id: String,
    pub(crate) project: Option<String>,
}

impl Alone {
    /// `known`: the other projects the real store holds (`known_projects`), so a
    /// `cd` into one of them is judged as the live hook judges it.
    pub(crate) fn of(item: &Item, known: &[String]) -> Option<Alone> {
        let store = model::store::one_item_store_among(item, known).ok()?;
        Some(Alone { store, id: item.id.clone(), project: item.project.clone() })
    }

    /// Whether the hook's pipeline refuses `call` naming this rule - the
    /// session's project is the rule's own, and `root` is both the checkout
    /// and the working folder.
    pub(crate) fn refuses(&self, call: &Call, root: &Path) -> bool {
        let judged = guard_verdict::pre_tool(&self.store, &call.tool, Some(&call.input), self.project.as_deref(), Some(root), Some(root), None);
        judged.verdict.and_then(|v| v.rule_id).as_deref() == Some(self.id.as_str())
    }
}

/// The folder a command check is tried in: the rule's registered checkout
/// when it has one, else the store's own folder - never the process's
/// working folder, so a trial never depends on where it was run from.
pub(crate) fn command_root(store: &EventStore, project: Option<&str>) -> PathBuf {
    if let Ok(root) = project::registered_checkout(store, project) {
        return root;
    }
    store.path().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(std::env::temp_dir)
}

/// Whether `item`'s current check refuses the real shell call `command`,
/// tried through the hook's own pipeline - the one question field evidence
/// and the real-call replay ask of a command check. `root` is where it is
/// tried (`command_root`).
pub fn refuses_call(id: &str, item: &Item, command: &str, root: &Path) -> bool {
    refuses_call_among(id, item, command, root, &[])
}

/// `refuses_call`, in a world that also knows the projects `known` names.
pub fn refuses_call_among(id: &str, item: &Item, command: &str, root: &Path, known: &[String]) -> bool {
    let mut item = item.clone();
    item.id = id.to_string();
    // A recorded call carries no tool name. A rule anchored to a cmdlet (`Set-Content`)
    // watches PowerShell, so its call is read in that dialect: read as `sh`, a
    // parenthesised argument cut the command in two and the flag after it was "missing".
    let powershell_rule = command_anchor(&item.bindings)
        .and_then(|a| a.split_whitespace().next())
        .is_some_and(shell::is_cmdlet_name);
    let call = if powershell_rule { powershell(command) } else { bash(command) };
    Alone::of(&item, known).is_some_and(|alone| alone.refuses(&call, root))
}

/// Every project the store holds a live item of: what the hook calls "a known
/// project" when it reads where a command runs (`guard_verdict::segment_projects`).
///
/// A memory that cannot be read knows no project here: every trial that uses this list reads the
/// store itself and reports that failure.
pub fn known_projects(store: &EventStore) -> Vec<String> {
    let Ok(live) = crate::live::live_items(store) else { return Vec::new() };
    let mut projects: Vec<String> = live.into_iter().filter_map(|li| li.item.project).collect();
    projects.sort();
    projects.dedup();
    projects
}

/// Whether `item`'s check refuses the call `tool`/`input`, tried in `root`
/// through the hook's own pipeline - for a reader that builds its own forms
/// (`prove`), so it never calls a guard arm directly.
pub(crate) fn pipeline_refuses(item: &Item, tool: &str, input: &Value, root: &Path) -> bool {
    let call = Call { shown: String::new(), tool: tool.to_string(), input: input.clone() };
    Alone::of(item, &[]).is_some_and(|alone| alone.refuses(&call, root))
}

/// `refuses_call`, in the folder `command_root` picks for `store`.
pub fn refuses_call_in(store: &EventStore, id: &str, item: &Item, command: &str) -> bool {
    refuses_call_known(store, id, item, command, &known_projects(store))
}

/// `refuses_call_in`, for a reader that tries many calls and read
/// `known_projects` once: that read folds the whole live set, so asking it
/// again per call is what made a doctor over a big store take a minute more.
pub fn refuses_call_known(store: &EventStore, id: &str, item: &Item, command: &str, known: &[String]) -> bool {
    refuses_call_among(id, item, command, &command_root(store, item.project.as_deref()), known)
}

/// The item's first Command anchor.
pub(crate) fn command_anchor(bindings: &[Binding]) -> Option<&str> {
    bindings.iter().find_map(|b| match b {
        Binding::Target { kind: TargetKind::Command, value } => Some(value.as_str()),
        _ => None,
    })
}

/// For a forbidden check on a command: which of its literals the trial's
/// built form refused and which it let through, by the forms `attempts`
/// holds (`<anchor> <literal>`, which the trial writes after its own "your
/// forbidden... on...: " label). A literal with no such form tried (a
/// collapsed check, another kind of check) is in neither list.
pub fn literals_by_outcome(item: &Item, attempts: &[model::store::TrialAttempt]) -> (Vec<String>, Vec<String>) {
    let (Some(Check::Forbidden { literals }), Some(anchor)) = (&item.check, command_anchor(&item.bindings)) else {
        return (Vec::new(), Vec::new());
    };
    let anchor = anchor.split_whitespace().collect::<Vec<_>>().join(" ");
    let (mut refused, mut let_through) = (Vec::new(), Vec::new());
    for literal in literals {
        let form = format!("{anchor} {literal}");
        let tried_form = format!(": {form}");
        match attempts.iter().find(|a| a.form == form || a.form.ends_with(&tried_form)).map(|a| a.outcome) {
            Some(model::store::AttemptOutcome::Refused) => refused.push(literal.clone()),
            Some(model::store::AttemptOutcome::LetThrough) => let_through.push(literal.clone()),
            None => {}
        }
    }
    (refused, let_through)
}

/// Whether a Command anchor names a tool rather than a shell command: one
/// word, a capital first letter (`Agent`, `WebFetch`) or an MCP tool name.
/// Such a call carries no command; the hook reads its tool name.
pub(crate) fn is_tool_name(anchor: &str) -> bool {
    let one_word = !anchor.trim().contains(char::is_whitespace);
    one_word && (anchor.starts_with("mcp__") || anchor.chars().next().is_some_and(|c| c.is_ascii_uppercase()))
}

/// The call a `Requires` check is tried with: its binding, carrying the
/// trigger when the trigger is a literal INSIDE the bound command rather than
/// the binding itself. A star trigger (`/thor*`) is tried with its stem and a
/// made-up continuation, `{anchor} {stem}-probe`, or the binding alone when
/// it already carries the stem.
pub(crate) fn requires_attempt(item: &Item, anchor: &str) -> String {
    match &item.check {
        Some(Check::Requires { when, .. }) if !gate::requires_trigger_names_a_binding(when, &item.bindings) => {
            let when = when.trim();
            match shell::star_stem(when) {
                Some(stem) if anchor.contains(stem) => anchor.to_string(),
                Some(stem) => format!("{anchor} {stem}-probe"),
                None if anchor.contains(when) => anchor.to_string(),
                None => format!("{anchor} {when}"),
            }
        }
        _ => anchor.to_string(),
    }
}
