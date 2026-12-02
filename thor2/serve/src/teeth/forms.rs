//! The calls built from a check: the forms a check is tried on, and trying them.

use super::*;

// ------------------------------------------------------------------ forms

/// The file a file check is tried on: its path relative to the checkout, the
/// absolute path, and its content as it stands.
#[derive(Debug, Clone)]
pub(crate) struct FileTried {
    pub(crate) rel: String,
    pub(crate) abs: PathBuf,
    pub(crate) content: String,
}

/// The forms of one check: every forbidden form must be refused and every
/// clean one let through for it to bite.
pub(crate) struct Forms {
    pub(crate) forbidden: Vec<Call>,
    pub(crate) clean: Vec<Call>,
    pub(crate) collapsed: bool,
    pub(crate) file: Option<FileTried>,
}

/// What trying one check showed.
#[derive(Debug, Clone)]
pub(crate) struct Tried {
    pub(crate) forbidden: Vec<(Call, bool)>,
    pub(crate) clean: Vec<(Call, bool)>,
    pub(crate) collapsed: bool,
    pub(crate) file: Option<FileTried>,
    /// Why no forms could be built, when none could.
    pub(crate) none: Option<String>,
}

impl Tried {
    pub(crate) fn bites(&self) -> bool {
        !self.forbidden.is_empty() && self.forbidden.iter().all(|(_, r)| *r) && self.clean.iter().all(|(_, r)| !*r)
    }

    pub(crate) fn reaches(&self) -> bool {
        self.forbidden.iter().any(|(_, r)| *r)
    }

    pub(crate) fn clean_failed(&self) -> Vec<String> {
        self.clean.iter().filter(|(_, r)| *r).map(|(c, _)| c.shown.clone()).collect()
    }

    /// Why a check that reaches does not bite, naming the forms it talks
    /// about: the clean forms it refuses, and the forms it names that it lets
    /// through. Either list can be empty, never both once `bites()` is false.
    pub(crate) fn why_not_biting(&self) -> String {
        let named = |calls: Vec<&str>| calls.iter().map(|c| format!("'{c}'")).collect::<Vec<_>>().join(" and ");
        fn shown(forms: &[(Call, bool)], refused: bool) -> Vec<&str> {
            forms.iter().filter(|(_, r)| *r == refused).map(|(c, _)| c.shown.as_str()).collect()
        }
        let (refused, let_through) = (shown(&self.forbidden, true), shown(&self.forbidden, false));
        let clean_refused = shown(&self.clean, true);
        match (clean_refused.is_empty(), let_through.is_empty()) {
            (false, true) => format!("it refuses {}, which a check must let through", named(clean_refused)),
            (false, false) => format!(
                "it refuses {}, which a check must let through, and lets {} through, which a check must refuse",
                named(clean_refused),
                named(let_through)
            ),
            (true, false) if refused.is_empty() => {
                format!("it lets {} through, and a check must refuse every form it names", named(let_through))
            }
            (true, false) => format!(
                "it refuses {} but lets {} through, and a check must refuse every form it names",
                named(refused),
                named(let_through)
            ),
            (true, true) => "no form of it could be tried".to_string(),
        }
    }

    /// "'git push --force' (refused), 'git push' (let through)".
    pub(crate) fn listed(&self) -> String {
        self.forbidden
            .iter()
            .chain(self.clean.iter())
            .map(|(c, r)| format!("{} ({})", c.shown, if *r { "refused" } else { "let through" }))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The text of a file, or why it cannot be read.
fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

/// The file a check path names in `root`: the file itself, or - for a
/// folder - its first direct child (sorted) for which `pick` holds.
pub(crate) fn target_file(root: &Path, path: &str, pick: impl Fn(&str) -> bool) -> Result<FileTried, String> {
    let abs = root.join(path);
    if abs.is_file() {
        let content = read_text(&abs)?;
        return Ok(FileTried { rel: path.to_string(), abs, content });
    }
    if abs.is_dir() {
        let mut children: Vec<PathBuf> = std::fs::read_dir(&abs)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        children.sort();
        for child in children {
            let Ok(content) = read_text(&child) else { continue };
            if pick(&content) {
                let name = child.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let rel = format!("{}/{name}", path.trim_end_matches(['/', '\\']));
                return Ok(FileTried { rel, abs: child, content });
            }
        }
        return Err(format!("no file directly inside {path} fits this check"));
    }
    Err(format!("{path} does not exist"))
}

fn write_call(file: &FileTried, content: &str, shown: String) -> Call {
    Call {
        shown,
        tool: "Write".to_string(),
        input: json!({ "file_path": file.abs.to_string_lossy(), "content": content }),
    }
}

/// The file minus its first line that overlaps no occurrence of `literal`,
/// and that line's number (1-based) - `None` when every line overlaps one
/// (F17: a literal spanning several lines keeps all of them).
pub(crate) fn minus_unrelated_line(content: &str, literal: &str) -> Option<(String, usize)> {
    let mut occurrences: Vec<(usize, usize)> = Vec::new();
    let mut from = 0;
    while let Some(at) = content.get(from..).and_then(|c| c.find(literal)) {
        let start = from + at;
        occurrences.push((start, start + literal.len()));
        from = start + literal.chars().next().map_or(1, char::len_utf8);
    }
    let mut start = 0;
    for (n, line) in content.split_inclusive('\n').enumerate() {
        let end = start + line.len();
        let overlaps = occurrences.iter().any(|(a, b)| *a < end && start < *b);
        if !overlaps {
            let mut out = String::with_capacity(content.len());
            out.push_str(&content[..start]);
            out.push_str(&content[end..]);
            return Some((out, n + 1));
        }
        start = end;
    }
    None
}

/// The forms of `item`'s own check (see this module's doc comment), built in
/// `root` (the registered checkout, or `command_root` for a command check).
/// `Err` says why none can be built: nothing this check can reach.
pub(crate) fn forms(item: &Item, root: &Path) -> Result<Forms, String> {
    let none = |why: &str| Err(why.to_string());
    match &item.check {
        None => none("this rule carries no check"),
        Some(Check::Forbidden { literals }) => {
            if let Some(anchor) = command_anchor(&item.bindings).filter(|a| shell::names_a_tool(a)) {
                // A TOOL by its name (N14): the same tool-call form the
                // `requires` branch builds. A whole-tool ban is tried with the
                // tool itself (refused) and with a shell command that only
                // names it, and a sibling tool of the same server (let through);
                // a value literal is tried inside the tool's input.
                let tool_call = |prompt: &str| Call {
                    shown: format!("{anchor} with '{prompt}'"),
                    tool: anchor.to_string(),
                    input: json!({ "prompt": prompt }),
                };
                let collapsed = literals.iter().any(|l| l.eq_ignore_ascii_case(anchor));
                let mut clean = vec![bash(&format!("echo {anchor}"))];
                if let Some((server, _)) = anchor.strip_prefix("mcp__").and_then(|rest| rest.rsplit_once("__")) {
                    clean.push(Call {
                        shown: format!("mcp__{server}__other-trial with 'trial'"),
                        tool: format!("mcp__{server}__other-trial"),
                        input: json!({ "prompt": "trial" }),
                    });
                }
                if collapsed {
                    return Ok(Forms { forbidden: vec![tool_call("trial")], clean, collapsed: true, file: None });
                }
                clean.insert(0, tool_call("trial"));
                // A `key=value` literal addresses one input field: it is tried
                // as that field, and the same field with a longer value is
                // let through (the literal stands on token boundaries).
                let field_call = |key: &str, value: &str| Call {
                    shown: format!("{anchor} with {key}={value}"),
                    tool: anchor.to_string(),
                    input: json!({ key: value }),
                };
                for (key, value) in literals.iter().filter_map(|l| shell::field_token(l)) {
                    clean.push(field_call(key, &format!("{value}2")));
                }
                let forbidden = literals
                    .iter()
                    .map(|l| match shell::field_token(l) {
                        Some((key, value)) => field_call(key, value),
                        None => tool_call(l),
                    })
                    .collect();
                return Ok(Forms { forbidden, clean, collapsed: false, file: None });
            }
            if let Some(anchor) = command_anchor(&item.bindings) {
                let anchor = anchor.split_whitespace().collect::<Vec<_>>().join(" ");
                let words: Vec<&str> = anchor.split(' ').collect();
                let collapsed = literals.iter().any(|l| !l.is_empty() && shell::literal_at_boundary(&anchor, l));
                if collapsed {
                    let mut clean = vec![bash(&format!("echo {anchor}"))];
                    if words.len() >= 2 {
                        clean.push(bash(&format!("{} --version", words[0])));
                    }
                    if words.len() >= 3 {
                        clean.push(bash(&words[..words.len() - 1].join(" ")));
                    }
                    return Ok(Forms { forbidden: vec![bash(&format!("{anchor} x"))], clean, collapsed: true, file: None });
                }
                let forbidden = literals.iter().map(|l| bash(&format!("{anchor} {l}"))).collect();
                let mut clean = vec![bash(&anchor)];
                clean.extend(legit::clean_forms(&anchor).iter().filter(|f| **f != anchor).map(|f| bash(f)));
                return Ok(Forms { forbidden, clean, collapsed: false, file: None });
            }
            if item.bindings.iter().any(|b| matches!(b, Binding::Always)) {
                let file = FileTried { rel: "thor-trial.txt".to_string(), abs: root.join("thor-trial.txt"), content: String::new() };
                let forbidden = literals
                    .iter()
                    .map(|l| write_call(&file, l, format!("writing '{}' into a file", gate::shown_literal(l))))
                    .collect();
                let clean = vec![write_call(&file, "", "writing an empty file".to_string())];
                return Ok(Forms { forbidden, clean, collapsed: false, file: None });
            }
            none("a forbidden check reaches a call only through a command anchor, and a written file only through an always binding - this rule has neither")
        }
        Some(Check::Requires { when, required, exempt }) => {
            let Some(anchor) = command_anchor(&item.bindings) else {
                return none("a requires check reaches a call only through a command anchor, and this rule has none");
            };
            let Some(answer) = required.first().map(|a| shell::sample_answer(a)) else { return none("the required set is empty") };
            let inner = !gate::requires_trigger_names_a_binding(when, &item.bindings);
            if is_tool_name(anchor) {
                let trigger = if inner { shell::star_stem(when.trim()).map_or(when.trim().to_string(), |s| format!("{s}-probe")) } else { "trial".to_string() };
                let tool_call = |prompt: String| Call {
                    shown: format!("{anchor} with '{prompt}'"),
                    tool: anchor.to_string(),
                    input: json!({ "prompt": prompt }),
                };
                // A `key=value` answer addresses one input field: the clean call
                // carries that field, and the same field with a longer value
                // is one more call the rule still refuses.
                let with_field = |tail: &str| {
                    let (key, value) = shell::field_token(answer)?;
                    let value = format!("{value}{tail}");
                    Some(Call {
                        shown: format!("{anchor} with '{trigger}' and {key}={value}"),
                        tool: anchor.to_string(),
                        input: json!({ "prompt": trigger, key: value }),
                    })
                };
                let mut forbidden = vec![tool_call(trigger.clone())];
                let mut clean = match with_field("") {
                    Some(call) => vec![call],
                    None => vec![tool_call(format!("{trigger} {answer}"))],
                };
                forbidden.extend(with_field("2"));
                if inner {
                    clean.push(tool_call("trial".to_string()));
                }
                // An exemption is tried too: a call holding only what it lists
                // must pass, and the same call with one foreign value more in
                // the first listed field must still be refused.
                if let Some((passes, refused)) = exempt_forms(anchor, &trigger, exempt) {
                    clean.push(passes);
                    forbidden.push(refused);
                }
                return Ok(Forms { forbidden, clean, collapsed: false, file: None });
            }
            let attempt = requires_attempt(item, anchor);
            let mut clean = vec![bash(&format!("{attempt} {answer}"))];
            if attempt != anchor {
                clean.push(bash(anchor));
            }
            clean.extend(legit::clean_forms(anchor).iter().map(|f| bash(f)));
            // MULTI-STATEMENT POWERSHELL: the hook reads a
            // PowerShell call statement by statement, so the trial does too. The
            // statement carrying the anchor is refused without its answer and
            // let through with it, whatever stands before it; a statement that
            // only ASSIGNS a path ending in the anchor runs nothing.
            let mut forbidden = vec![bash(&attempt)];
            forbidden.extend(["Get-Date", "$x=1"].map(|before| powershell(&format!("{before}; {attempt}"))));
            clean.extend(["Get-Date", "$x=1"].map(|before| powershell(&format!("{before}; {attempt} {answer}"))));
            let assigned = if anchor.contains(char::is_whitespace) { anchor.to_string() } else { format!("C:\\tools\\{anchor}") };
            clean.push(powershell(&format!("$x='{assigned}'; Get-Item $x")));
            Ok(Forms { forbidden, clean, collapsed: false, file: None })
        }
        Some(Check::Absent { path, literal }) => absent_forms(root, path, std::slice::from_ref(literal)),
        Some(Check::AbsentAll { path, literals }) => absent_forms(root, path, literals),
        Some(Check::PathExists { path }) => {
            let abs = root.join(path);
            let inside = if abs.is_dir() { abs.join("thor-trial.txt") } else { abs };
            let file = FileTried { rel: path.clone(), abs: inside, content: String::new() };
            let elsewhere = FileTried { rel: String::new(), abs: root.join("thor-trial-elsewhere.txt"), content: String::new() };
            Ok(Forms {
                forbidden: vec![write_call(&file, "x", format!("a write to {path}"))],
                clean: vec![write_call(&elsewhere, "x", "a write outside it".to_string())],
                collapsed: false,
                file: None,
            })
        }
        Some(Check::Contains { path, literal }) => {
            let file = target_file(root, path, |c| c.contains(literal.as_str()))?;
            let lit = gate::shown_literal(literal);
            let forbidden = vec![Call {
                shown: format!("an Edit removing '{lit}'"),
                tool: "Edit".to_string(),
                input: json!({ "file_path": file.abs.to_string_lossy(), "old_string": literal, "new_string": "", "replace_all": true }),
            }];
            let mut clean = vec![
                write_call(&file, &file.content, "the file as it stands".to_string()),
                Call {
                    shown: format!("an Edit keeping '{lit}'"),
                    tool: "Edit".to_string(),
                    input: json!({ "file_path": file.abs.to_string_lossy(), "old_string": literal, "new_string": format!("{literal}\n") }),
                },
            ];
            if let Some((without, line)) = minus_unrelated_line(&file.content, literal) {
                clean.push(write_call(&file, &without, format!("the file without line {line}")));
            }
            Ok(Forms { forbidden, clean, collapsed: false, file: Some(file) })
        }
    }
}

/// The two calls that try a `requires` exemption: one holding exactly the
/// listed values (it passes) and the same one with a foreign value added to
/// the first listed field (it is still refused). `None` without an exemption.
fn exempt_forms(anchor: &str, trigger: &str, exempt: &[String]) -> Option<(Call, Call)> {
    let mut fields: Vec<(&str, Vec<&str>)> = Vec::new();
    for (field, value) in exempt.iter().filter_map(|t| shell::exempt_token(t)) {
        if value.is_empty() {
            continue;
        }
        match fields.iter_mut().find(|(f, _)| *f == field) {
            Some((_, values)) => values.push(value),
            None => fields.push((field, vec![value])),
        }
    }
    let first = fields.first()?.0.to_string();
    let build = |foreign: bool| {
        let mut input = serde_json::Map::new();
        input.insert("prompt".to_string(), json!(trigger));
        for (field, values) in &fields {
            let mut held: Vec<String> = values.iter().map(|v| v.to_string()).collect();
            if foreign && *field == first {
                held.push("thor-trial-foreign.example.test".to_string());
            }
            input.insert(field.to_string(), json!(held));
        }
        Call {
            shown: format!(
                "{anchor} with {}",
                fields.iter().map(|(f, v)| format!("{f}={}", v.join(","))).collect::<Vec<_>>().join(" ")
                    + if foreign { " plus a foreign value (the exemption must not cover it)" } else { " (the exemption)" }
            ),
            tool: anchor.to_string(),
            input: serde_json::Value::Object(input),
        }
    };
    Some((build(false), build(true)))
}

fn absent_forms(root: &Path, path: &str, literals: &[String]) -> Result<Forms, String> {
    let file = target_file(root, path, |_| true)?;
    let forbidden = literals
        .iter()
        .map(|l| write_call(&file, &format!("{}\n{l}", file.content), format!("writing '{}' into {}", gate::shown_literal(l), file.rel)))
        .collect();
    let clean = vec![write_call(&file, &file.content, format!("{} as it stands", file.rel))];
    Ok(Forms { forbidden, clean, collapsed: false, file: Some(file) })
}

/// Try `item`'s check through the pipeline, every form.
pub(crate) fn try_check(item: &Item, root: &Path, known: &[String]) -> Tried {
    let built = match forms(item, root) {
        Ok(f) => f,
        Err(why) => return Tried { forbidden: vec![], clean: vec![], collapsed: false, file: None, none: Some(why) },
    };
    let Some(alone) = Alone::of(item, known) else {
        return Tried { forbidden: vec![], clean: vec![], collapsed: false, file: None, none: Some("the rule could not be built into a trial store".to_string()) };
    };
    let forbidden = built.forbidden.into_iter().map(|c| {
        let refused = alone.refuses(&c, root);
        (c, refused)
    });
    let forbidden: Vec<(Call, bool)> = forbidden.collect();
    let clean: Vec<(Call, bool)> = built.clean.into_iter().map(|c| {
        let refused = alone.refuses(&c, root);
        (c, refused)
    }).collect();
    Tried { forbidden, clean, collapsed: built.collapsed, file: built.file, none: None }
}
