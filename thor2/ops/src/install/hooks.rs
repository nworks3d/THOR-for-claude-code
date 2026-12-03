use super::*;

/// One hook this installer knows how to place: which event fires it, an
/// optional matcher (Claude Code's PreToolUse groups carry one; SessionStart
/// and UserPromptSubmit do not), and the exact command line to run.
#[derive(Debug, Clone)]
pub struct HookSpec {
    pub event: &'static str,
    pub matcher: Option<&'static str>,
    pub command: String,
}

/// Start `serve --version` once, the way a hook would start it, and say in
/// plain words why not when it cannot be started. A program that is on disk but
/// blocked (Windows Smart App Control, an antivirus) makes every hook fail open:
/// Claude Code records an error and carries on, and THOR never speaks. `None`
/// when it ran and exited cleanly. Writes nothing.
pub fn launch_problem(serve_exe: &Path) -> Option<String> {
    let mut command = std::process::Command::new(serve_exe);
    command.arg("--version");
    launch_problem_of(&mut command, serve_exe, LAUNCH_TIME_LIMIT)
}

/// How long `serve --version` may take before the installer calls it hung.
const LAUNCH_TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// `launch_problem` for an already built command, so a program that never answers does not
/// hold the installer for ever.
pub(crate) fn launch_problem_of(command: &mut std::process::Command, serve_exe: &Path, limit: std::time::Duration) -> Option<String> {
    thor_core::process::without_console_window(command);
    match thor_core::process::output_within(command, None, limit) {
        Ok(thor_core::process::Finished::TimedOut) => Some(format!(
            "{} did not answer within {} seconds when asked for its version, so a hook that calls it would hang too. \
             An antivirus scanning the program is the usual cause: the assistant waits a minute and runs this again.",
            serve_exe.display(),
            limit.as_secs()
        )),
        Err(e) => Some(format!(
            "{} could not be started ({e}). Windows or your antivirus is probably blocking it (Smart App Control and \
             Code Integrity do this to programs they do not know), or the file is damaged. THOR does not change that \
             setting: the assistant takes the person through the few clicks in Windows Security that allow the program (or downloads THOR again), then runs this again.",
            serve_exe.display()
        )),
        Ok(thor_core::process::Finished::Done(out)) if !out.status.success() => Some(format!(
            "{} started but exited with {} when asked for its version, so a hook that calls it would fail too. The assistant \
             downloads THOR again (the install command does it), then runs this again.",
            serve_exe.display(),
            out.status
        )),
        Ok(_) => None,
    }
}

/// The four hooks the CONTRACT asks for: session start, before a tool call,
/// per prompt, and at the end of a turn (Stop) - all four calling the same
/// `serve hook --db <db>` command,
/// exactly like the `hook` subcommand of `serve/src/bin/serve.rs` (run by `cmd_hook` in
/// `serve/src/bin/serve/hook_entry.rs`) expects
/// (it tells the events apart by the JSON payload's `hook_event_name`, not by
/// which command line ran it).
///
/// The `--db` goes BEFORE the subcommand, because that is where `serve`'s CLI puts it
/// (`serve --db <DB> hook`, a global option on the parser, not on the subcommand). With it
/// after, every hook would exit with "unexpected argument '--db'"; hooks fail open, so
/// nothing would complain and the memory would simply never speak.
pub fn standard_hooks(serve_exe: &str, db: &str) -> Vec<HookSpec> {
    let command = format!("\"{serve_exe}\" --db \"{db}\" hook");
    CONNECTION_EVENTS
        .iter()
        .map(|&event| HookSpec { event, matcher: (event == "PreToolUse").then_some("*"), command: command.clone() })
        .collect()
}

/// The four Claude Code events THOR connects to, all calling the same command: the `hook`
/// command tells them apart by the payload's own `hook_event_name`. `Stop` carries the
/// Response Guard; leaving it out lets untidy replies through, and `doctor` checks all four.
pub const CONNECTION_EVENTS: [&str; 4] = ["SessionStart", "PreToolUse", "UserPromptSubmit", "Stop"];

/// What happened to one hook on this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookOutcome {
    Added,
    AlreadyPresent,
    /// An older hook of ours was pointing at a binary that is no longer on
    /// disk, and this run repointed it. See `stale_thor_command`.
    Replaced,
    /// A hook of ours written in shell form, rewritten in place to exec form
    /// (Windows). Needs a Claude Code restart to take effect.
    Upgraded,
}

/// The executable a hook command calls, when the command has the shape this
/// installer writes: `"<exe>" --db "<db>" hook`.
pub(crate) fn exe_in_command(command: &str) -> Option<&str> {
    let rest = command.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

/// True iff `group` holds a command that calls a binary with the same FILE
/// NAME as `exe`, at a path that no longer exists.
///
/// When the binaries move and the installer runs again, the skip check compares the whole
/// command line, so a different path would read as a different hook and a second one would be
/// appended. The stale entry calls a binary that is not there, and a hook that cannot run
/// fails open: the memory never speaks again and nothing reports it.
///
/// Deliberately narrow on two counts. Only a binary with the SAME file name
/// is considered, so nobody else's hook is ever touched. And only one that is
/// GONE: a hook pointing at a binary that still exists is left exactly where
/// it is, because somebody running two stores on purpose must not silently
/// lose one of them.
pub(crate) fn stale_thor_command(group: &Value, exe: &str) -> Option<String> {
    let ours = Path::new(exe).file_name()?;
    for hook in group.get("hooks")?.as_array()? {
        if hook.get("type").and_then(Value::as_str) != Some("command") {
            continue;
        }
        let Some(command) = hook.get("command").and_then(Value::as_str) else { continue };
        let Some(their_exe) = hook_exe(hook) else { continue };
        if Path::new(&their_exe).file_name() == Some(ours) && !Path::new(&their_exe).exists() {
            return Some(command.to_string());
        }
    }
    None
}

/// Whether command words are THOR's serve program ending in `hook`.
pub(crate) fn words_are_serve_hook(words: &[String]) -> bool {
    let stem = words.first().and_then(|w| Path::new(w).file_stem()).and_then(|s| s.to_str()).unwrap_or_default();
    stem.eq_ignore_ascii_case("serve") && words.last().is_some_and(|w| w == "hook")
}

/// The memory a backup hook names (the word after `--db`), flattened.
pub(crate) fn backup_db(words: &[String]) -> Option<&str> {
    words.windows(2).find(|p| p[0] == "--db").map(|p| p[1].as_str())
}

/// Whether command words are THOR's backup program (the daily safety copy).
pub(crate) fn words_are_backup_hook(words: &[String]) -> bool {
    let stem = words.first().and_then(|w| Path::new(w).file_stem()).and_then(|s| s.to_str()).unwrap_or_default();
    stem.eq_ignore_ascii_case("backup") && backup_db(words).is_some()
}

/// Whether `spec` words are one of THOR's own hooks, which a reinstall moves
/// instead of adding beside: the serve program, or the backup of one memory.
pub(crate) fn is_thor_spec(spec: &[String]) -> bool {
    words_are_serve_hook(spec) || words_are_backup_hook(spec)
}

/// Whether `hook` is the same kind of THOR hook as `spec`, wherever it points:
/// a serve hook beside a serve spec, a backup of the same memory beside a backup spec.
pub(crate) fn same_thor_kind(hook: &Value, spec: &[String]) -> bool {
    let Some(words) = hook_words(hook) else { return false };
    if words_are_serve_hook(spec) {
        words_are_serve_hook(&words)
    } else if words_are_backup_hook(spec) {
        words_are_backup_hook(&words) && backup_db(&words) == backup_db(spec)
    } else {
        false
    }
}

/// The command line of a hook entry, for the report of what was replaced.
pub(crate) fn hook_line(hook: &Value) -> String {
    let command = hook.get("command").and_then(Value::as_str).unwrap_or_default();
    match hook.get("args").and_then(Value::as_array) {
        Some(args) => std::iter::once(command).chain(args.iter().filter_map(Value::as_str)).collect::<Vec<_>>().join(" "),
        None => command.to_string(),
    }
}

/// Write `spec` into the first of THOR's serve hooks in `array` (keeping its
/// group and matcher) and take every other serve hook of THOR's out. Returns the
/// command line that was replaced, or `None` when there was none.
pub(crate) fn repoint_serve_hook(array: &mut Vec<Value>, spec: &HookSpec, exec: bool) -> Option<String> {
    let spec_words = command_words(&spec.command);
    let mut old = None;
    for group in array.iter_mut() {
        let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else { continue };
        if let Some(hook) = hooks.iter_mut().find(|h| same_thor_kind(h, &spec_words)) {
            old = Some(hook_line(hook));
            write_spec(hook, spec, exec);
            break;
        }
    }
    let old = old?;
    remove_other_serve_hooks(array, &spec_words);
    Some(old)
}

/// Remove THOR's serve hooks whose words differ from `keep`, and a group that
/// held only those. A group with anything else keeps it. Returns the command
/// lines that went.
pub(crate) fn remove_other_serve_hooks(array: &mut Vec<Value>, keep: &[String]) -> Vec<String> {
    let mut removed = Vec::new();
    for group in array.iter_mut() {
        let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else { continue };
        let before = hooks.len();
        hooks.retain(|h| {
            let other = same_thor_kind(h, keep) && hook_words(h).is_some_and(|words| words != keep);
            if other {
                removed.push(hook_line(h));
            }
            !other
        });
        // Only a group this removal emptied goes; a group somebody left empty stays.
        if hooks.len() < before && hooks.is_empty() {
            group["hooks"] = Value::Null;
        }
    }
    array.retain(|g| !g.get("hooks").is_some_and(Value::is_null));
    removed
}

#[derive(Debug, Clone)]
pub struct InstallReport {
    pub results: Vec<(String, HookOutcome)>,
    pub backup_path: Option<std::path::PathBuf>,
    /// The commands this run repointed, each one an older hook of ours that
    /// was calling a binary no longer on disk. Reported so a move never
    /// happens silently.
    pub replaced: Vec<String>,
}

/// True iff `group` (one element of `hooks.<event>`) already contains a
/// `{"type":"command","command": command}` entry, regardless of its matcher.
/// Matching on the command line is deliberate: it is the one field that
/// identifies "this is THOR's hook" without also depending on how a matcher
/// happened to be phrased.
///
/// "The same command" means the same program and the same arguments in any spelling of the
/// paths (see `same_spelling`), so running the installer with `C:/x/thor.db` over hooks
/// written as `C:\x\thor.db` does not append a duplicate of every hook.
pub(crate) fn group_has_command(group: &Value, command: &str) -> bool {
    group
        .get("hooks")
        .and_then(Value::as_array)
        .map(|hooks| hooks.iter().any(|h| hook_words(h).is_some_and(|words| words == command_words(command))))
        .unwrap_or(false)
}

/// One word of a command line (or one argument) with its path spelling
/// flattened: `\` becomes `/`, a Windows `\\?\` prefix goes, and on Windows
/// the case goes too (its file system ignores case; other systems do not).
pub(crate) fn flatten_word(word: &str) -> String {
    let flat = word.replace('\\', "/");
    let flat = flat.strip_prefix("//?/").unwrap_or(&flat);
    if cfg!(windows) {
        flat.to_lowercase()
    } else {
        flat.to_string()
    }
}

/// Split a command line into words, honouring double quotes only, so a quoted
/// and an unquoted spelling of the same path reduce to the same word. A
/// backslash is NOT an escape here: on Windows it is the path separator.
pub(crate) fn command_words(command: &str) -> Vec<String> {
    raw_command_words(command).iter().map(|w| flatten_word(w)).collect()
}

/// `command_words` without the path flattening: the words exactly as written,
/// quotes removed. Exec form needs them this way (a program and its arguments).
pub(crate) fn raw_command_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let mut quoted = false;
    for ch in command.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                in_word = true;
            }
            c if c.is_whitespace() && !quoted => {
                if in_word {
                    words.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            c => {
                current.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        words.push(current);
    }
    words
}

/// The words of one hook entry, flattened, whichever form it is in: shell form
/// (`"command"` is the whole line) or exec form (`"command"` is the program and
/// `"args"` its arguments, one argument per element).
pub(crate) fn hook_words(hook: &Value) -> Option<Vec<String>> {
    if hook.get("type").and_then(Value::as_str) != Some("command") {
        return None;
    }
    let command = hook.get("command").and_then(Value::as_str)?;
    match hook.get("args").and_then(Value::as_array) {
        None => Some(command_words(command)),
        Some(args) => {
            let mut words = vec![flatten_word(command)];
            words.extend(args.iter().filter_map(Value::as_str).map(flatten_word));
            Some(words)
        }
    }
}

/// The program one hook entry runs, in either form.
pub(crate) fn hook_exe(hook: &Value) -> Option<String> {
    let command = hook.get("command").and_then(Value::as_str)?;
    if hook.get("args").is_some_and(Value::is_array) {
        return Some(command.to_string());
    }
    exe_in_command(command).map(str::to_string)
}

/// Write `spec` into one hook entry. Exec form (Windows): the program in
/// `command`, each argument its own element of `args`, and `onFailure:
/// continue` so a hook that cannot start never blocks the call it watches.
/// Shell form: the whole line in `command`, and no `args`.
pub(crate) fn write_spec(hook: &mut Value, spec: &HookSpec, exec: bool) {
    let words = raw_command_words(&spec.command);
    match (exec, words.split_first()) {
        (true, Some((program, args))) => {
            hook["command"] = json!(program);
            hook["args"] = json!(args);
            hook["onFailure"] = json!("continue");
        }
        _ => {
            hook["command"] = json!(spec.command);
            if let Some(object) = hook.as_object_mut() {
                object.remove("args");
            }
        }
    }
}

/// Whether THOR's hooks are written in exec form on this system: Windows runs
/// a shell-form line in PowerShell when Git Bash is not installed, and there a
/// quoted program path followed by arguments does not parse.
pub(crate) fn exec_form_here() -> bool {
    cfg!(windows)
}

/// True iff two command lines call the same program with the same arguments,
/// ignoring only path spelling: separators, case on Windows, and quoting. A
/// different program, a different store path or a different flag is still a
/// different command; nothing here compares more loosely than that.
pub fn same_spelling(a: &str, b: &str) -> bool {
    a == b || command_words(a) == command_words(b)
}

pub(crate) fn new_group(spec: &HookSpec, exec: bool) -> Value {
    let mut hook = json!({ "type": "command" });
    write_spec(&mut hook, spec, exec);
    let mut group = json!({ "hooks": [ hook ] });
    if let Some(matcher) = spec.matcher {
        group["matcher"] = json!(matcher);
    }
    group
}

/// Replace the whole file at `path` in ONE piece: the text goes to a
/// temporary file in the same folder and is renamed over the target, so a crash
/// or a full disk in the middle never leaves the person's file half written, and a
/// reader (Claude Code reads its own settings whenever it likes) sees the old file
/// or the new one, never a mixture. `std::fs::write` truncates the file first and
/// writes after, and that is the window a half file lives in.
///
/// A file that is a link is replaced where it points and the link stays (a dotfiles
/// manager keeps `settings.json` as a link, and a rename over the link itself would
/// swap it for a plain file that no longer follows the repository it came from).
/// The bytes are the caller's: the byte-order mark and the line endings are exactly
/// what is handed in.
pub fn write_in_one_piece(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    serve::store_dir::write_always(&target, contents)
}

/// Save `raw` (the file as it is NOW) to `<path>.bak`, but only when no backup
/// exists yet. The first backup is the file as the user had it before THOR, and
/// the "Remove THOR completely" steps rely on it: a later write (a second
/// install, `--set-backup`, a replaced tool-server entry) must never replace
/// it with a file THOR has already touched. Returns the path of the backup.
/// Written in one piece: a copy cut off halfway would be kept for ever as "the
/// file as the user had it".
pub fn backup_once(path: &Path, raw: &str) -> std::io::Result<std::path::PathBuf> {
    let backup = path.with_extension(match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => format!("{ext}.bak"),
        None => "bak".to_string(),
    });
    if !backup.exists() {
        write_in_one_piece(&backup, raw)?;
    }
    Ok(backup)
}

/// Install `specs` into the settings JSON at `path`.
///
/// - Missing file: starts from `{}` (a fresh install has nothing to preserve).
/// - Existing file that is not valid JSON, or not a JSON object, or whose
///   `hooks` key (or one `hooks.<event>` key) is not the shape this tool
///   expects: refused with a reason. Nothing is written.
/// - Otherwise: the file is backed up to `<path>.bak` first (copied verbatim,
///   before any parse result is acted on; an existing `.bak` is kept, see
///   `backup_once`), then for each spec, its event's
///   array gets exactly one new group appended IF no existing group in that
///   array already carries the same command - every other group (anyone
///   else's hook, or THOR's own from an earlier install) is left byte-for-
///   byte as it was.
pub fn install_hooks(path: &Path, specs: &[HookSpec]) -> anyhow::Result<InstallReport> {
    install_hooks_as(path, specs, exec_form_here())
}

/// `install_hooks` with the form chosen by the caller (`exec` true writes the
/// exec form of the module docs of `write_spec`). A hook of ours that is
/// already there in shell form is rewritten in place to exec form when `exec`
/// is true (outcome `Upgraded`); a hook that is not ours is never touched.
pub fn install_hooks_as(path: &Path, specs: &[HookSpec], exec: bool) -> anyhow::Result<InstallReport> {
    let ((results, replaced), backup_path) = edit_config_file(path, |original| plan_hooks(path, original, specs, exec))?;
    Ok(InstallReport { results, backup_path, replaced })
}

/// What a hook install learned: the outcome per hook, and the stale commands it replaced.
type HookPlan = (Vec<(String, HookOutcome)>, Vec<String>);

/// What `install_hooks_as` writes into the settings text it was given (`None`: no file yet).
fn plan_hooks(path: &Path, original: Option<&str>, specs: &[HookSpec], exec: bool) -> anyhow::Result<Edit<HookPlan>> {
    let original = original.unwrap_or("{}");
    let had_bom = original.starts_with(thor_core::json_config::BOM);
    let raw = thor_core::json_config::strip_bom(original).to_string();

    let mut root: Value = serde_json::from_str(&raw).map_err(|e| {
        anyhow::anyhow!(
            "{} is not valid JSON ({e}) - refusing to touch it; fix the JSON first, or point --settings at a different file",
            path.display()
        )
    })?;
    anyhow::ensure!(
        root.is_object(),
        "{} does not contain a JSON object at the top level - refusing to touch it",
        path.display()
    );

    if root.get("hooks").is_some() {
        anyhow::ensure!(
            root["hooks"].is_object(),
            "{}'s \"hooks\" key is not a JSON object - refusing to touch a shape this tool does not recognise",
            path.display()
        );
    } else {
        root["hooks"] = json!({});
    }

    for spec in specs {
        if let Some(existing) = root["hooks"].get(spec.event) {
            anyhow::ensure!(
                existing.is_array(),
                "{}'s \"hooks.{}\" key is not a JSON array - refusing to touch a shape this tool does not recognise",
                path.display(),
                spec.event
            );
        }
    }

    let mut results = Vec::new();
    let mut replaced = Vec::new();
    for spec in specs {
        let array = root["hooks"]
            .as_object_mut()
            .unwrap()
            .entry(spec.event)
            .or_insert_with(|| json!([]));
        let array = array.as_array_mut().expect("checked above: this key is an array");

        if array.iter().any(|group| group_has_command(group, &spec.command)) {
            let wanted = command_words(&spec.command);
            let mut upgraded = false;
            if exec {
                for group in array.iter_mut() {
                    let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else { continue };
                    for hook in hooks.iter_mut() {
                        let shell_form = hook.get("args").is_none();
                        if shell_form && hook_words(hook).is_some_and(|words| words == wanted) {
                            write_spec(hook, spec, true);
                            upgraded = true;
                        }
                    }
                }
            }
            // Another set of THOR's own serve hooks (another program folder or
            // another memory) beside this one is taken out: one THOR per account.
            let removed = if is_thor_spec(&wanted) { remove_other_serve_hooks(array, &wanted) } else { Vec::new() };
            let outcome = if !removed.is_empty() {
                replaced.extend(removed);
                HookOutcome::Replaced
            } else if upgraded {
                HookOutcome::Upgraded
            } else {
                HookOutcome::AlreadyPresent
            };
            results.push((spec.event.to_string(), outcome));
            continue;
        }

        // One of THOR's own serve hooks that points somewhere else (another
        // program folder, another memory, a program that is gone) is repointed
        // here, never left beside a second one. Recognised by the serve program
        // and `hook` as its last word, wherever it points.
        if is_thor_spec(&command_words(&spec.command)) {
            if let Some(old) = repoint_serve_hook(array, spec, exec) {
                replaced.push(old);
                results.push((spec.event.to_string(), HookOutcome::Replaced));
                continue;
            }
        }

        // Before appending, look for one of OURS that has gone stale: same
        // binary name, path that no longer exists. Repointing it beats
        // appending a second hook beside a dead one, which is what would
        // happen after a move (see `stale_thor_command`).
        let ours = exe_in_command(&spec.command).unwrap_or_default().to_string();
        let mut repointed = None;
        for group in array.iter_mut() {
            let Some(old) = stale_thor_command(group, &ours) else { continue };
            if let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                for hook in hooks.iter_mut() {
                    if hook.get("command").and_then(Value::as_str) == Some(old.as_str()) {
                        write_spec(hook, spec, exec);
                    }
                }
            }
            repointed = Some(old);
            break;
        }

        match repointed {
            Some(old) => {
                replaced.push(old);
                results.push((spec.event.to_string(), HookOutcome::Replaced));
            }
            None => {
                array.push(new_group(spec, exec));
                results.push((spec.event.to_string(), HookOutcome::Added));
            }
        }
    }

    let pretty = serde_json::to_string_pretty(&root)?;
    Ok(Edit::Write { text: thor_core::json_config::with_bom(pretty + "\n", had_bom), value: (results, replaced) })
}
