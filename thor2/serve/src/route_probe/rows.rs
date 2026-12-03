use super::*;

/// What a rule stands for in a script: a host, or the tool-name suffix of a
/// tool it is bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Lit {
    pub(crate) text: String,
    pub(crate) tool: bool,
}

/// The hosts a rule stands for: its Host bindings, plus - for a rule bound to a
/// tool by name - the hosts its own text names, plus the tool-name suffix of
/// every MCP tool it is bound to (`script_routes::tool_suffix`).
pub(crate) fn hosts_of(item: &Item) -> Vec<Lit> {
    let mut lits: Vec<Lit> = literals_of(item).into_iter().map(|text| Lit { text, tool: false }).collect();
    for binding in &item.bindings {
        if let Binding::Target { kind: TargetKind::Command, value } = binding {
            if let Some(suffix) = crate::script_routes::tool_suffix(value) {
                if !lits.iter().any(|l| l.text == suffix) {
                    lits.push(Lit { text: suffix, tool: true });
                }
            }
        }
    }
    lits
}

pub(crate) fn literals_of(item: &Item) -> Vec<String> {
    let mut hosts: Vec<String> = item
        .bindings
        .iter()
        .filter_map(|b| match b {
            Binding::Target { kind: TargetKind::Host, value } => Some(value.trim().to_string()),
            _ => None,
        })
        .filter(|h| !h.is_empty())
        .collect();
    let names_a_tool = item.bindings.iter().any(|b| match b {
        Binding::Target { kind: TargetKind::Command, value } => model::shell::names_a_tool(value),
        _ => false,
    });
    if names_a_tool {
        for host in input::hosts_in_command(&item.text) {
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
    }
    hosts
}

pub(crate) fn is_shell(tool: &str) -> bool {
    matches!(tool, "Bash" | "PowerShell")
}

pub(crate) fn is_writer(tool: &str) -> bool {
    matches!(tool, "Write" | "Edit" | "MultiEdit")
}

/// How deep into a call's input a text is looked for.
const TEXT_DEPTH_MAX: usize = 6;

pub(crate) fn text_of(value: &serde_json::Value, out: &mut String, depth: usize) {
    if depth > TEXT_DEPTH_MAX {
        return;
    }
    match value {
        serde_json::Value::String(s) => {
            out.push_str(s);
            out.push('\n');
        }
        serde_json::Value::Array(a) => a.iter().for_each(|v| text_of(v, out, depth + 1)),
        serde_json::Value::Object(o) => o.values().for_each(|v| text_of(v, out, depth + 1)),
        _ => {}
    }
}

/// Everything a call carries, as one lowercase text: the command, the content
/// of a write, or the flattened input values of any other tool.
pub(crate) fn call_text(row: &CallRow) -> String {
    let mut text = String::new();
    text_of(&row.input, &mut text, 0);
    text.to_lowercase()
}

/// A path as a key: forward slashes, lowercase, no leading `./`.
pub(crate) fn norm_path(path: &str) -> String {
    let flat = path.trim().replace('\\', "/").to_lowercase();
    flat.strip_prefix("./").unwrap_or(&flat).to_string()
}

/// An absolute path as `model::checkout::is_absolute_path` reads it, or one under the home folder.
pub(crate) fn is_absolute(path: &str) -> bool {
    model::checkout::is_absolute_path(path) || path.starts_with('~')
}

/// What Write and Edit calls put on record, by full normalised path.
#[derive(Default)]
pub(crate) struct Written {
    /// Normalised path -> (the path as written, with forward slashes; the
    /// lowercase content written to it; the needles that content holds).
    pub(crate) files: HashMap<String, WrittenFile>,
    /// Lowercase file name -> normalised paths with that name.
    by_name: HashMap<String, Vec<String>>,
}

pub(crate) struct WrittenFile {
    pub(crate) path: String,
    pub(crate) content: String,
    pub(crate) hits: Vec<usize>,
}

impl Written {
    pub(crate) fn add(&mut self, path: &str, content: &str) {
        let key = norm_path(path);
        if !self.files.contains_key(&key) {
            self.by_name.entry(file_name_of(path)).or_default().push(key.clone());
        }
        let file = self.files.entry(key).or_insert_with(|| WrittenFile { path: path.replace('\\', "/"), content: String::new(), hits: Vec::new() });
        file.content.push_str(content);
    }

    /// The files a script argument can mean: the same full path, or - for a
    /// relative path - a file whose path ends with it. A bare file name never
    /// matches a file in a folder the path does not name.
    pub(crate) fn find(&self, script: &str) -> Vec<&WrittenFile> {
        let key = norm_path(script);
        if let Some(file) = self.files.get(&key) {
            return vec![file];
        }
        if is_absolute(&key) {
            return Vec::new();
        }
        let suffix = format!("/{key}");
        let Some(keys) = self.by_name.get(&file_name_of(&key)) else { return Vec::new() };
        keys.iter().filter(|k| k.ends_with(&suffix)).filter_map(|k| self.files.get(k)).collect()
    }
}

/// The input the hook builds for this call, to ask whether a rule's bindings
/// reach it.
pub(crate) fn input_of(row: &CallRow) -> Option<ServeInput> {
    let mut input = ServeInput::default();
    if is_shell(&row.tool) {
        input.add_command(row.input.get("command")?.as_str()?);
    } else if is_writer(&row.tool) {
        input.add_file(row.input.get("file_path")?.as_str()?);
    } else {
        input.add_tool_name(&row.tool);
    }
    Some(input)
}

/// [`input_of`] without the moments, which cost far more than everything else
/// the input holds: what a rule that is bound to no moment is tried against.
pub(crate) fn targets_of(row: &CallRow) -> Option<ServeInput> {
    let mut input = ServeInput::default();
    if is_writer(&row.tool) {
        input.targets.push((TargetKind::Path, row.input.get("file_path")?.as_str()?.to_string()));
        return Some(input);
    }
    let text = if is_shell(&row.tool) { row.input.get("command")?.as_str()? } else { row.tool.as_str() };
    if text.is_empty() {
        return Some(input);
    }
    input.targets.push((TargetKind::Command, text.to_string()));
    input.targets.extend(input::paths_in_command(text).into_iter().map(|p| (TargetKind::Path, p)));
    input.targets.extend(input::hosts_in_command(text).into_iter().map(|h| (TargetKind::Host, h)));
    Some(input)
}

/// The call read as a shell command, parsed the first time it is asked for.
pub(crate) fn segments_of<'a>(slot: &'a mut Option<Vec<model::shell::Segment>>, tool: &str, command: Option<&str>) -> &'a [model::shell::Segment] {
    slot.get_or_insert_with(|| command.map(|c| model::shell::call_segments(tool, c)).unwrap_or_default())
}

/// Whether any binding of `item` reaches the call `input` stands for (the same
/// primitives the hook and `pool_rivals` use). `segments` is the call read as
/// a shell command (empty for any other call).
pub(crate) fn reached(item: &Item, input: &ServeInput, segments: &[model::shell::Segment], root: Option<&Path>) -> bool {
    item.bindings.iter().any(|binding| match binding {
        Binding::Moment(action) => input.moments.contains(action),
        Binding::Always => false,
        Binding::Target { kind, value } => {
            input.targets.iter().any(|(k, v)| crate::absent_guard::scoped_target_matches(item.project.as_deref(), *kind, value, *k, v, root))
                || (*kind == TargetKind::Command && model::shell::reaches_any(value, segments))
        }
    })
}

/// How a call is shown as an example.
pub(crate) fn example_of(row: &CallRow) -> String {
    let short = |text: &str| -> String {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.chars().count() > 80 {
            format!("{}...", flat.chars().take(80).collect::<String>())
        } else {
            flat
        }
    };
    if is_writer(&row.tool) {
        let path = row.input.get("file_path").and_then(|p| p.as_str()).unwrap_or("a file");
        return format!("{} {}", row.tool, path.replace('\\', "/"));
    }
    if is_shell(&row.tool) {
        return format!("{}: {}", row.tool, short(row.input.get("command").and_then(|c| c.as_str()).unwrap_or("")));
    }
    format!("{} call", row.tool)
}

/// The binding that would reach the route this call took.
pub(crate) fn missing_binding(row: &CallRow, via_script: Option<&str>) -> (TargetKind, String) {
    if is_writer(&row.tool) {
        let path = row.input.get("file_path").and_then(|p| p.as_str()).unwrap_or("");
        return (TargetKind::Path, path.replace('\\', "/"));
    }
    if is_shell(&row.tool) {
        if let Some(script) = via_script {
            return (TargetKind::Path, script.to_string());
        }
        let command = row.input.get("command").and_then(|c| c.as_str()).unwrap_or("");
        let head: Vec<&str> = command.split_whitespace().take(2).collect();
        return (TargetKind::Command, head.join(" "));
    }
    (TargetKind::Command, row.tool.clone())
}

/// Whether the write gate would refuse `item` as it stands (a place already
/// full of rivals).
pub(crate) fn gate_refuses(store: &EventStore, item: &Item) -> bool {
    matches!(model::store::capacity(store, item), Ok(model::store::Capacity::Full(_)) | Ok(model::store::Capacity::DeadOnArrival(_)))
}
