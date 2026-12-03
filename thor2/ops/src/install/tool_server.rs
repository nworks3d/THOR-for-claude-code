use super::*;

/// What happened to the tool-server registration on this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerOutcome {
    Added,
    AlreadyPresent,
    Replaced,
}

#[derive(Debug, Clone)]
pub struct ServerReport {
    pub outcome: ServerOutcome,
    /// The command the previous entry under this name pointed at, when this
    /// run replaced one. Reported so an upgrade never happens silently.
    pub replaced: Option<String>,
    pub backup_path: Option<std::path::PathBuf>,
}

/// Register the tool server an agent calls to WRITE to its memory, under
/// `mcpServers.<name>` in `path`.
///
/// The hooks alone are a one-way street: they hand facts to the agent and can
/// stop a wrong write, but nothing the agent decides ever gets back into the
/// memory. That is why this is part of installing rather than a follow-up
/// step someone reads about later and skips.
///
/// Same non-negotiables as `install_hooks`, for the same reasons: back up
/// first, refuse a file that is not valid JSON rather than starting a fresh
/// one over it, and never touch an entry this tool did not put there.
///
/// One deliberate difference. Hooks live in a LIST, so a foreign hook is
/// simply appended past. A server lives under a NAME, and there can only be
/// one `thor`. An existing entry that differs is therefore REPLACED, and the
/// command it pointed at comes back in the report. Refusing instead
/// would make an upgrade impossible - the 1.0 entry would stay registered and
/// the person would believe 2.0 was installed - and replacing it quietly
/// would be worse still.
pub fn install_tool_server(
    path: &Path,
    name: &str,
    exe: &str,
    args: &[String],
) -> anyhow::Result<ServerReport> {
    let ((outcome, replaced), backup_path) = edit_config_file(path, |original| plan_tool_server(path, original, name, exe, args))?;
    Ok(ServerReport { outcome, replaced, backup_path })
}

/// What `install_tool_server` writes into the text it was given (`None`: no file yet).
fn plan_tool_server(path: &Path, original: Option<&str>, name: &str, exe: &str, args: &[String]) -> anyhow::Result<Edit<(ServerOutcome, Option<String>)>> {
    let original = original.unwrap_or("{}");
    let had_bom = original.starts_with(thor_core::json_config::BOM);
    let raw = thor_core::json_config::strip_bom(original).to_string();

    let mut root: Value = serde_json::from_str(&raw).map_err(|e| {
        anyhow::anyhow!(
            "{} is not valid JSON ({e}) - refusing to touch it; fix the JSON first, or point --mcp-json at a different file",
            path.display()
        )
    })?;
    anyhow::ensure!(
        root.is_object(),
        "{} does not contain a JSON object at the top level - refusing to touch it",
        path.display()
    );

    if root.get("mcpServers").is_some() {
        anyhow::ensure!(
            root["mcpServers"].is_object(),
            "{}'s \"mcpServers\" key is not a JSON object - refusing to touch a shape this tool does not recognise",
            path.display()
        );
    } else {
        root["mcpServers"] = json!({});
    }

    let entry = json!({
        "type": "stdio",
        "command": exe,
        "args": args,
    });

    let previous = root["mcpServers"].get(name).cloned();
    let outcome = match &previous {
        Some(old) if same_server_entry(old, &entry) => ServerOutcome::AlreadyPresent,
        Some(_) => ServerOutcome::Replaced,
        None => ServerOutcome::Added,
    };

    // Nothing to write, so nothing to back up either: a re-run on an already
    // correct file leaves it byte-for-byte alone, including its formatting.
    if outcome == ServerOutcome::AlreadyPresent {
        return Ok(Edit::Keep((outcome, None)));
    }

    root["mcpServers"]
        .as_object_mut()
        .expect("checked above: this key is an object")
        .insert(name.to_string(), entry);

    let replaced = previous
        .as_ref()
        .and_then(|p| p.get("command"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|_| outcome == ServerOutcome::Replaced);
    let pretty = serde_json::to_string_pretty(&root)?;
    Ok(Edit::Write { text: thor_core::json_config::with_bom(pretty + "\n", had_bom), value: (outcome, replaced) })
}

/// True iff `old` is the entry `new` would write, up to path spelling: the
/// same keys, `type` and any other key exact, and `command` and every `args`
/// word equal after `flatten_word` (separators, case on Windows, quoting). An
/// extra key, a different program or a different store path is a real
/// difference and still gets the entry replaced.
pub(crate) fn same_server_entry(old: &Value, new: &Value) -> bool {
    if old == new {
        return true;
    }
    let (Some(o), Some(n)) = (old.as_object(), new.as_object()) else { return false };
    if o.len() != n.len() || o.keys().any(|k| !n.contains_key(k)) {
        return false;
    }
    let words = |v: &Value| v.as_str().map(command_words);
    o.iter().all(|(key, theirs)| {
        let ours = &n[key];
        match key.as_str() {
            "command" => words(theirs).is_some() && words(theirs) == words(ours),
            "args" => match (theirs.as_array(), ours.as_array()) {
                (Some(t), Some(u)) => {
                    t.len() == u.len() && t.iter().zip(u).all(|(x, y)| words(x).is_some() && words(x) == words(y))
                }
                _ => false,
            },
            _ => theirs == ours,
        }
    })
}
