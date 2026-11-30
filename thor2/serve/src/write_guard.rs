//! THE FILES ONLY CLAUDE CODE AND THOR WRITE (always on, no rule in the memory).
//!
//! The owner's words are read from Claude Code's saved conversation, and THOR keeps its
//! own memory, state files and programs in folders of its own. If an assistant could write
//! into those it could forge what the owner said, or change the guard that watches it. So the
//! PreToolUse hook refuses, with nothing done, a call that WRITES to
//!
//! (a) a saved conversation: a `.jsonl` file under the `projects` folder of Claude Code's
//!     folder (the home folder's `.claude`, or `CLAUDE_CONFIG_DIR`);
//! (b) THOR's memory file or any file in the folder it lives in;
//! (c) THOR's own programs (the folder the running program sits in).
//!
//! Covered: the Write, Edit, MultiEdit and NotebookEdit tools, and shell commands (Bash and
//! PowerShell) in which such a path is the TARGET of a write: a redirect into it, tee, cp / mv /
//! Copy-Item / Move-Item onto it (a mv or Move-Item OUT of it removes it too), rm / del /
//! Remove-Item, Set-Content, Add-Content, Out-File, Clear-Content, sed -i, truncate, and
//! `git checkout --` or `git restore` of it. Reading these files, and copying them elsewhere,
//! stays free. Paths compare without regard to case and with either slash, `~` and the usual
//! home variables are expanded, `..` is resolved, a trailing dot or `::$DATA` is dropped, and a
//! `\\localhost\c$` share or an 8.3 short name is read as the path it stands for. Trees copied or
//! extracted into these folders, wildcard and piped deletes and `-EncodedCommand` are read too
//! (`docs/WHAT-THOR-DOES.md`, D7b). A shell can build a path at run time (a variable, a command
//! substitution, a script file that writes it, `eval`, a link made in an earlier step): that
//! cannot be seen here, and this guard does not claim to see it. THOR's own programs and the installer are not hooked,
//! so they are not affected.

use std::path::{Path, PathBuf};

mod forms;
mod interp;

/// The folders and files this guard keeps, already normalised for comparison.
#[derive(Debug, Clone, Default)]
pub struct Protected {
    /// The folder THOR's memory file lives in.
    pub store_dir: Option<String>,
    /// The folder THOR's programs run from.
    pub programs_dir: Option<String>,
    /// Claude Code's folders: where saved conversations are kept (`<dir>/projects`).
    pub claude_dirs: Vec<String>,
    /// (variable name in lower case, value) pairs used to expand a path.
    vars: Vec<(String, String)>,
    /// File names kept wherever they live, in lower case (`with_name_lock`): a write aimed at a path
    /// ending in one of them is refused, whatever folder it is spelled into and however the name is
    /// spelled (brace forms, backslash escapes, quotes split inside it).
    names: Vec<String>,
    /// When set, a locked name counts only inside this folder (an absolute path in it, or a relative
    /// name while the working folder is in it); a file of that name elsewhere is free.
    name_dir: Option<String>,
}

impl Protected {
    /// The real ones: the memory's folder, the running program's folder, Claude Code's folders.
    pub fn current(db: &Path) -> Self {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf));
        let mut claude = Vec::new();
        if let Some(dir) = crate::claude_dirs::config_dir_var() {
            claude.push(PathBuf::from(dir));
        }
        if let Some(home) = crate::claude_dirs::home_dir() {
            claude.push(home.join(".claude"));
        }
        Self::new(db.parent(), exe_dir.as_deref(), &claude)
    }

    /// Explicit folders (tests, and `current`).
    pub fn new(store_dir: Option<&Path>, programs_dir: Option<&Path>, claude_dirs: &[PathBuf]) -> Self {
        let mut vars = Vec::new();
        for name in ["LOCALAPPDATA", "USERPROFILE", "HOME", "APPDATA", "HOMEDRIVE", "HOMEPATH", "CLAUDE_CONFIG_DIR", "PROGRAMDATA"] {
            if let Some(value) = std::env::var_os(name).filter(|v| !v.is_empty()) {
                vars.push((name.to_ascii_lowercase(), fold(&value.to_string_lossy())));
            }
        }
        // A hook may start with only one of the two home variables set: each stands for the other.
        for (from, to) in [("userprofile", "home"), ("home", "userprofile")] {
            if !vars.iter().any(|(n, _)| n == to) {
                if let Some(value) = vars.iter().find(|(n, _)| n == from).map(|(_, v)| v.clone()) {
                    vars.push((to.to_string(), value));
                }
            }
        }
        let keep = |p: &Path| non_empty(forms::clean_path(&fold(&p.to_string_lossy())));
        Protected {
            store_dir: store_dir.and_then(keep),
            programs_dir: programs_dir.and_then(keep),
            claude_dirs: claude_dirs.iter().filter_map(|p| keep(p)).collect(),
            vars,
            names: Vec::new(),
            name_dir: None,
        }
    }

    /// A guard that keeps nothing but files with these names (see `names`).
    pub fn with_name_lock(names: &[&str]) -> Self {
        Protected { names: names.iter().map(|n| n.to_ascii_lowercase()).collect(), ..Protected::default() }
    }

    /// The same guard that also keeps files with these names.
    pub fn and_name_lock(mut self, names: &[&str]) -> Self {
        self.names.extend(names.iter().map(|n| n.to_ascii_lowercase()));
        self
    }

    /// The same lock, kept only inside one folder (the memory's folder).
    pub fn with_name_lock_in(dir: Option<&Path>, names: &[&str]) -> Self {
        let name_dir = dir.and_then(|d| non_empty(forms::clean_path(&fold(&d.to_string_lossy()))));
        Protected { name_dir, ..Protected::with_name_lock(names) }
    }

    /// The same guard that also keeps files with these names, but only inside the memory's folder.
    pub fn and_name_lock_in_store(mut self, names: &[&str]) -> Self {
        self.names.extend(names.iter().map(|n| n.to_ascii_lowercase()));
        self.name_dir = self.store_dir.clone();
        self
    }

    /// Whether a path as written in a call ends in a locked file name, in any of its spellings, and
    /// sits where the lock holds.
    fn names_a_locked_file(&self, written: &str, cwd: Option<&str>) -> bool {
        self.names.iter().any(|name| spells_name(written, name)) && self.in_lock_folder(written, cwd)
    }

    /// Whether a path (as written) is inside the folder the name lock is limited to. Without a
    /// folder, or when the place cannot be worked out, it is.
    fn in_lock_folder(&self, written: &str, cwd: Option<&str>) -> bool {
        let Some(dir) = &self.name_dir else { return true };
        let inside = |p: &str| p == dir || p.starts_with(&format!("{dir}/"));
        brace_forms(written).iter().any(|form| {
            // A folder given by a variable that is not known (`$STOREDIR/x`) may be this one.
            if form.trim_matches(|c| c == '"' || c == '\'').starts_with(['$', '%']) {
                return true;
            }
            let place = match form.rfind(['/', '\\']) {
                Some(i) => self.resolve(&form[..=i], cwd),
                None => match cwd {
                    Some(c) => fold(c),
                    None => return true,
                },
            };
            !is_absolute(&place) || inside(&place)
        })
    }

    /// Whether the text names a locked file where the lock holds (a one-line .NET write).
    fn mention_in_lock_folder(&self, text: &str, cwd: Option<&str>) -> bool {
        match &self.name_dir {
            None => true,
            Some(dir) => self.expand(text).contains(dir.as_str()) || cwd.is_some_and(|c| fold(c).starts_with(dir.as_str())),
        }
    }

    /// The names a wildcard is tried against in the memory's folder: state files and locked names.
    fn store_samples(&self) -> Vec<String> {
        STATE_SAMPLES.iter().map(|s| s.to_string()).chain(self.names.iter().cloned()).collect()
    }

    /// Whether a name pattern (`-name`, `-Filter`) could match a state file, a locked name, a saved
    /// conversation or one of THOR's programs.
    fn pattern_could_match_state(&self, pattern: &str) -> bool {
        self.store_samples().iter().map(String::as_str).chain(PROJECT_SAMPLES).chain(ANY_SAMPLES).any(|s| forms::wildcard_matches(pattern, s))
    }

    /// Whether a glob in a write target could match a protected file: its folder is a protected
    /// folder (or the lock's) and its name pattern could match a state file, a locked name, a saved
    /// conversation or one of THOR's programs.
    fn glob_names_protected_file(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        if !forms::has_wildcard(&path) {
            return false;
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let Some(last) = segs.last() else { return false };
        let in_dir = |dir: &str| {
            let dir_segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
            segs.len() > dir_segs.len() && (0..dir_segs.len()).all(|i| forms::wildcard_matches(segs[i], dir_segs[i]))
        };
        let samples = self.store_samples();
        let lock_dir = self.name_dir.as_ref().or(self.store_dir.as_ref());
        (self.store_dir.as_deref().is_some_and(in_dir) && samples.iter().any(|s| forms::wildcard_matches(last, s)))
            || (self.name_dir.as_deref().is_some_and(in_dir) && self.names.iter().any(|s| forms::wildcard_matches(last, s)))
            || (lock_dir.is_none() && self.names.iter().any(|s| forms::wildcard_matches(last, s)))
            || (self.programs_dir.as_deref().is_some_and(in_dir) && ANY_SAMPLES.iter().any(|s| forms::wildcard_matches(last, s)))
            || (self.projects_dirs().iter().any(|d| in_dir(d)) && (PROJECT_SAMPLES.iter().any(|s| forms::wildcard_matches(last, s)) || forms::wildcard_could_end_with(last, ".jsonl")))
    }

    /// Whether a text holds a locked file name in any of its spellings (a one-line program).
    fn mentions_a_locked_file(&self, text: &str) -> bool {
        self.names.iter().any(|name| brace_forms(text).iter().any(|f| plain_spelling(f).contains(name.as_str())))
    }

    /// The folders where saved conversations are kept.
    fn projects_dirs(&self) -> Vec<String> {
        self.claude_dirs.iter().map(|d| format!("{d}/projects")).collect()
    }

    /// The protected folders themselves.
    fn protected_dirs(&self) -> Vec<String> {
        let mut dirs: Vec<String> = Vec::new();
        dirs.extend(self.store_dir.clone());
        dirs.extend(self.programs_dir.clone());
        dirs.extend(self.projects_dirs());
        dirs
    }

    /// A path as written in a call, in comparison form. A relative path is read against the
    /// folder the command works in (`cwd`) when that is known.
    fn resolve(&self, written: &str, cwd: Option<&str>) -> String {
        let path = self.expand(written);
        if path.is_empty() {
            return path;
        }
        if is_absolute(&path) {
            return forms::clean_path(&path);
        }
        match cwd {
            // A target led by a variable (`$n.new.exe`) is not known; it is read inside the working
            // folder, which only matters when that folder is a protected one.
            // A variable followed by a folder separator (`$S/out`) is most likely an absolute folder.
            Some(_) if path.starts_with(['$', '%']) && path.contains('/') => path,
            Some(dir) => forms::clean_path(&fold(&format!("{dir}/{path}"))),
            None => path,
        }
    }

    /// Whether a removal or move of this path takes a protected folder with it: the folder
    /// itself, or a folder that holds it.
    fn removal_protects(&self, written: &str, cwd: Option<&str>) -> bool {
        if self.protects(written, cwd) {
            return true;
        }
        let path = self.resolve(written, cwd);
        if path.is_empty() || !is_absolute(&path) || path.ends_with(':') {
            return false;
        }
        if self.protected_dirs().iter().any(|dir| *dir == path || dir.starts_with(&format!("{path}/"))) {
            return true;
        }
        // A folder of a saved conversation (`projects/<project>`, `projects/<project>/<session>`).
        let last = path.rsplit('/').next().unwrap_or("");
        if !last.contains('.') && self.projects_dirs().iter().any(|d| path.starts_with(&format!("{d}/"))) {
            return true;
        }
        self.wildcard_removes_protected(&path)
    }

    /// Whether a wildcard path (`<store>/*`, `<store>/thor.db*`, `projects/*/*.jsonl`, `C:/data/*`)
    /// takes a protected file, or a protected folder, with it. A pattern that cannot match a state
    /// file (`<store>/*.txt`) is free.
    fn wildcard_removes_protected(&self, path: &str) -> bool {
        if !forms::has_wildcard(path) {
            return false;
        }
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let mut kinds: Vec<(String, &[&str])> = Vec::new();
        let store_samples: Vec<String> = self.store_samples();
        let store_samples: Vec<&str> = store_samples.iter().map(String::as_str).collect();
        kinds.extend(self.store_dir.clone().map(|d| (d, &store_samples[..])));
        kinds.extend(self.programs_dir.clone().map(|d| (d, &ANY_SAMPLES[..])));
        kinds.extend(self.projects_dirs().into_iter().map(|d| (d, &PROJECT_SAMPLES[..])));
        kinds.iter().any(|(dir, samples)| {
            let dir_segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
            let shared = segs.len().min(dir_segs.len());
            if !(0..shared).all(|i| forms::wildcard_matches(segs[i], dir_segs[i])) {
                return false;
            }
            // The pattern names the folder or one above it, or reaches a file inside it.
            segs.len() <= dir_segs.len() || samples.iter().any(|s| forms::wildcard_matches(segs[segs.len() - 1], s))
        })
    }

    /// Whether copying or extracting a whole tree into this folder fills a protected place: the
    /// memory's folder itself, THOR's programs, a folder of saved conversations.
    fn receives_tree(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        if path.is_empty() || !is_absolute(&path) {
            return false;
        }
        let last = path.rsplit('/').next().unwrap_or("");
        let projects = self.projects_dirs();
        self.store_dir.as_deref() == Some(path.as_str())
            || self.programs_dir.as_deref().is_some_and(|d| path == d || path.starts_with(&format!("{d}/")))
            || projects.iter().any(|d| path == *d || (path.starts_with(&format!("{d}/")) && !last.contains('.')))
    }

    /// Whether a path is a protected folder, or inside one (a link to it would open it up).
    fn touches_dir(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        !path.is_empty() && self.protected_dirs().iter().any(|dir| path == *dir || path.starts_with(&format!("{dir}/")))
    }

    /// Whether a path as written in a call is one of the protected files.
    fn protects(&self, written: &str, cwd: Option<&str>) -> bool {
        // A shell brace expression (`owner-{p,x}.jsonl`) is every spelling it stands for.
        if written.contains('{') {
            return brace_forms(written).iter().any(|f| self.protects_one(f, cwd));
        }
        self.protects_one(written, cwd)
    }

    fn protects_one(&self, written: &str, cwd: Option<&str>) -> bool {
        self.names_a_locked_file(written, cwd) || self.protects_by_place(written, cwd) || self.glob_names_protected_file(written, cwd)
    }

    /// Whether a path as written in a call is a protected file because of the folder it is in.
    fn protects_by_place(&self, written: &str, cwd: Option<&str>) -> bool {
        let path = self.resolve(written, cwd);
        if path.is_empty() {
            return false;
        }
        let under = |dir: &str| path == dir || path.starts_with(&format!("{dir}/"));
        if self.programs_dir.as_deref().is_some_and(under) {
            return true;
        }
        if self.store_dir.as_deref().is_some_and(under) {
            let name = path.rsplit('/').next().unwrap_or("");
            // The memory and its state files. A file the owner edits by hand (the reply rules, the
            // work folders, the stale-rule switch, the judge and capture settings) and scripts,
            // logs and notes kept beside them are not state.
            let state = name.contains(".db") || [".json", ".jsonl", ".stamp"].iter().any(|e| name.ends_with(e));
            let by_hand = EDITED_BY_HAND.iter().any(|f| name.starts_with(f));
            if state && !by_hand {
                return true;
            }
        }
        if path.ends_with(".jsonl")
            && self.claude_dirs.iter().any(|d| path.starts_with(&format!("{d}/projects/"))) {
                return true;
            }
        false
    }

    /// The text of a path with `~` and the home variables written out, then folded.
    fn expand(&self, written: &str) -> String {
        let mut text = written.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
        let lower = text.to_ascii_lowercase();
        if lower == "~" || lower.starts_with("~/") || lower.starts_with("~\\") {
            if let Some((_, home)) = self.vars.iter().find(|(n, _)| n == "userprofile" || n == "home") {
                text = format!("{home}{}", &text[1..]);
            }
        }
        let mut out = fold(&text);
        // The longest names first, so `$homedrive` is not read as `$home` and `drive`.
        let mut vars: Vec<&(String, String)> = self.vars.iter().collect();
        vars.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
        for (name, value) in vars {
            for form in [format!("%{name}%"), format!("${{env:{name}}}"), format!("${{{name}}}")] {
                if out.contains(&form) {
                    out = out.replace(&form, value);
                }
            }
            for form in [format!("$env:{name}"), format!("${name}")] {
                out = replace_word(&out, &form, value);
            }
        }
        fold(&out)
    }

    /// Whether anything in a whole command text names a protected path (used for the one-line
    /// .NET and `New-Item` style writes, where the target is not a plain argument).
    /// Whether a text mentions a protected folder or file at all, with a trailing slash or not.
    fn mentions_any(&self, text: &str) -> bool {
        let folded = self.expand(text);
        self.protected_dirs().iter().any(|d| folded.contains(d.as_str()))
    }

    fn names_any(&self, text: &str) -> bool {
        let folded = self.expand(text);
        let mut dirs: Vec<&str> = Vec::new();
        dirs.extend(self.store_dir.as_deref());
        dirs.extend(self.programs_dir.as_deref());
        dirs.iter().any(|d| folded.contains(&format!("{d}/")))
            || (folded.contains(".jsonl") && self.claude_dirs.iter().any(|d| folded.contains(&format!("{d}/projects/"))))
    }
}

/// Names a wildcard is tried against: a state file of the memory's folder, any file of THOR's
/// programs, a saved conversation or a folder of one.
const STATE_SAMPLES: [&str; 9] = [
    "thor.db",
    "thor.db-wal",
    "thor.db-shm",
    "state.json",
    "session.jsonl",
    "mark.stamp",
    "real-calls.jsonl",
    "real-replies.jsonl",
    "session-watermark.json",
];
const ANY_SAMPLES: [&str; 3] = ["serve.exe", "install.exe", "data"];
const PROJECT_SAMPLES: [&str; 2] = ["session.jsonl", "project"];

/// Files in THOR's folder that the owner (or his assistant, on his word) edits by hand.
pub(crate) const EDITED_BY_HAND: [&str; 9] = [
    "guard-response-rulebook.json",
    "guard-capture-rulebook",
    "guard-capture-trigger",
    "guard-capture-mode",
    "guard-judge-config",
    "work-folders.json",
    "stale-guard-mode.json",
    "no-project-ask-mode.json",
    "thor-mode.json",
];

/// A text with the spellings that hide a file name taken out: lower case, no backslash, no
/// backtick, no quote. (A backslash is both a path separator and a shell escape; for a name check
/// only the characters matter, so both readings reduce to the same text.)
fn plain_spelling(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\\' | '`' | '\'' | '"')).collect::<String>().to_ascii_lowercase()
}

/// The strings a shell brace expression stands for, at most 64: `a{b,c}d` is `abd` and `acd`, and
/// `a{b}d` (which a shell leaves alone) is both `a{b}d` and `abd`. The text itself comes first.
fn brace_forms(text: &str) -> Vec<String> {
    let mut forms = vec![text.to_string()];
    let mut at = 0;
    while at < forms.len() && forms.len() < 64 {
        let form = forms[at].clone();
        at += 1;
        let Some(open) = form.find('{') else { continue };
        let Some(close) = form[open..].find('}').map(|c| c + open) else { continue };
        let inner = &form[open + 1..close];
        let (head, tail) = (&form[..open], &form[close + 1..]);
        let alternatives: Vec<&str> = inner.split(',').collect();
        if alternatives.len() == 1 {
            forms.push(format!("{head}{inner}{tail}"));
            continue;
        }
        for alt in alternatives {
            forms.push(format!("{head}{alt}{tail}"));
        }
    }
    forms
}

/// Whether `written` (a path, a redirect target, an argument) is a file called `name` (lower case),
/// however it is spelled: with brace forms, backslash escapes, quotes split inside the name, a
/// folder in front, or a Windows trailing dot or stream (`name:stream`) behind it.
fn spells_name(written: &str, name: &str) -> bool {
    brace_forms(written).iter().any(|form| {
        let plain = plain_spelling(form);
        let before_stream = plain.split(':').next().unwrap_or("");
        let trimmed = |t: &str| t.trim_end_matches(['.', ' ']).ends_with(name);
        trimmed(&plain) || trimmed(before_stream)
    })
}

/// Whether a comparison-form path starts at a root.
fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.as_bytes().get(1) == Some(&b':')
}

fn non_empty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// `form` replaced by `value` where no letter, digit or `_` follows it (`$home` in `$home/x`, not
/// in `$homedrive`).
fn replace_word(text: &str, form: &str, value: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(form) {
        let after = &rest[at + form.len()..];
        out.push_str(&rest[..at]);
        if after.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            out.push_str(form);
        } else {
            out.push_str(value);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A path in comparison form: lower case, forward slashes, `/c/x` as `c:/x`, no `.` or `..`
/// segments, no repeated slashes, no trailing slash.
fn fold(path: &str) -> String {
    let mut p = path.replace('\\', "/").to_ascii_lowercase();
    // The long-path forms `\\?\C:\x` and `\\.\C:\x` name the same file as `C:\x`.
    for prefix in ["//?/unc/", "//?/", "//./"] {
        if let Some(rest) = p.strip_prefix(prefix) {
            p = if prefix.ends_with("unc/") { format!("//{rest}") } else { rest.to_string() };
            break;
        }
    }
    // The administrative share of this computer's own drive (`//localhost/c$/x`) is `c:/x`.
    p = forms::unshare(&p);
    // Cygwin and WSL spell a drive `/cygdrive/c/x` and `/mnt/c/x`.
    for prefix in ["/cygdrive", "/mnt"] {
        let drive = p.strip_prefix(prefix).filter(|r| r.as_bytes().first() == Some(&b'/') && r.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) && r.as_bytes().get(2) == Some(&b'/'));
        if let Some(rest) = drive {
            p = rest.to_string();
            break;
        }
    }
    // `\\C:\\x` (a stray backslash before the drive) is `C:\\x`.
    if p.len() >= 3 && p.as_bytes()[0] == b'/' && p.as_bytes()[1].is_ascii_alphabetic() && p.as_bytes()[2] == b':' {
        p = p[1..].to_string();
    }
    let bytes = p.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b'/' {
        p = format!("{}:{}", bytes[1] as char, &p[2..]);
    }
    let absolute = p.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|l| !l.ends_with(':') && *l != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    if absolute { format!("/{joined}") } else { joined }
}

/// The one plain refusal.
fn refusal_text() -> String {
    "[THOR] That would change a file that only Claude Code and THOR write (a saved conversation, THOR's memory or its \
     own files, or THOR's programs), so nothing was done. Do not look for another way to write it. Reading these files, \
     or copying them somewhere else, is fine. To change one of THOR's settings use the matching option of the install \
     program (its --help lists them). If the change is really needed, tell the person in one plain sentence what and \
     why, and let them do it themselves."
        .to_string()
}

/// The hook's refusal of a call that writes to a protected file, or `None`.
///
/// `cwd` is the folder the call works in: a relative path is read against it, and a `cd` inside a
/// command moves it.
pub fn refusal(
    protected: &Protected,
    tool_name: &str,
    tool_input: Option<&serde_json::Value>,
    cwd: Option<&str>,
) -> Option<String> {
    writes_protected(protected, tool_name, tool_input, cwd).then(refusal_text)
}

/// Whether the call writes to a protected file (the test `refusal` is built on).
pub fn writes_protected(
    protected: &Protected,
    tool_name: &str,
    tool_input: Option<&serde_json::Value>,
    cwd: Option<&str>,
) -> bool {
    let Some(input) = tool_input else { return false };
    let cwd = cwd.map(fold).filter(|c| is_absolute(c));
    let cwd = cwd.as_deref();
    let names_a_protected_file = || {
        ["file_path", "filePath", "notebook_path", "notebookPath", "path", "destination", "target_path"]
            .iter()
            .any(|k| input.get(k).and_then(|v| v.as_str()).is_some_and(|p| protected.protects(p, cwd)))
    };
    let lower = tool_name.to_ascii_lowercase();
    match lower.as_str() {
        "edit" | "write" | "multiedit" | "notebookedit" => names_a_protected_file(),
        // THOR's own tools write the memory through the tool server, never a file of their own.
        _ if lower.starts_with("mcp__thor__") => false,
        // EVERY OTHER TOOL, not only Bash and PowerShell: the same
        // command through a terminal tool, a monitor or another server's file writer must not pass.
        // A tool that takes a `command` runs it in a shell, whatever the tool is called. A tool
        // whose own name says it changes a file is a file write on the path it is given; a tool
        // that only reads (Read, Grep, a search) is never refused here.
        _ => {
            input.get("command").and_then(|v| v.as_str()).is_some_and(|c| command_writes_protected(protected, c, cwd, 0))
                || (tool_changes_a_file(&lower) && names_a_protected_file())
        }
    }
}

/// Whether a tool's own name says it changes a file: the last part of the name (after the
/// server prefix of an `mcp__server__tool` name) holds a word for writing, moving or deleting.
fn tool_changes_a_file(lower_name: &str) -> bool {
    const CHANGES: [&str; 14] =
        ["write", "edit", "create", "save", "append", "delete", "remove", "move", "rename", "replace", "patch", "put", "upload", "copy"];
    let own = lower_name.rsplit("__").next().unwrap_or(lower_name);
    own.split(|c: char| !c.is_ascii_alphanumeric()).any(|word| CHANGES.iter().any(|change| word.starts_with(change)))
}

/// The words of every segment of a shell command (a segment ends at `;`, `&&`, `||`, `|`, `&` or a
/// new line), quotes taken out. Redirect targets are left out.
pub(crate) fn command_segments(command: &str) -> Vec<Vec<String>> {
    let mut segments = Vec::new();
    let mut segment: Vec<String> = Vec::new();
    let mut redirected = false;
    for tok in tokenize(command) {
        match tok {
            Tok::Word(w) => {
                if redirected {
                    redirected = false;
                } else {
                    segment.push(w);
                }
            }
            Tok::Redirect => redirected = true,
            Tok::Border(_) | Tok::Open => {
                segments.push(std::mem::take(&mut segment));
                redirected = false;
            }
        }
    }
    segments.push(segment);
    segments
}

/// One word of a command, or the marker of a redirect.
#[derive(Debug, PartialEq, Eq)]
enum Tok {
    Word(String),
    /// `>`, `>>` or `>|`: the next word is written to.
    Redirect,
    /// A segment border: `;`, `&&`, `||`, `|`, `&` or a new line.
    /// `true` for a pipe (`|`, not `||`): the next command reads what this one prints.
    Border(bool),
    /// A `(` that starts a word (deep reading only): what follows is a grouped expression.
    Open,
}

fn tokenize(command: &str) -> Vec<Tok> {
    tokenize_with(command, false)
}

/// `deep` also cuts at a `(` that starts a word and at its `)` (a subshell, a grouped expression)
/// and reads `>&file` as a redirect into `file`.
fn tokenize_with(command: &str, deep: bool) -> Vec<Tok> {
    let mut parens = 0usize;
    let chars: Vec<char> = command.chars().collect();
    let mut out = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut i = 0;
    let flush = |word: &mut String, in_word: &mut bool, out: &mut Vec<Tok>| {
        if *in_word {
            out.push(Tok::Word(std::mem::take(word)));
            *in_word = false;
        }
    };
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\'' | '"' => {
                in_word = true;
                i += 1;
                while i < chars.len() && chars[i] != c {
                    word.push(chars[i]);
                    i += 1;
                }
            }
            '`' if i + 1 < chars.len() => {
                in_word = true;
                i += 1;
                word.push(chars[i]);
            }
            c if c.is_whitespace() && c != '\n' => flush(&mut word, &mut in_word, &mut out),
            '(' if deep && !in_word => {
                parens += 1;
                out.push(Tok::Open);
            }
            ')' if deep && parens > 0 => {
                parens -= 1;
                flush(&mut word, &mut in_word, &mut out);
                out.push(Tok::Border(false));
            }
            '\n' | ';' | '|' | '&' => {
                // `>&` and `2>&1` are handled at the `>`; a lone `&` or `&&` is a border.
                flush(&mut word, &mut in_word, &mut out);
                let pipe = c == '|' && chars.get(i + 1) != Some(&'|');
                while i + 1 < chars.len() && matches!(chars[i + 1], '|' | '&') && c != '\n' && c != ';' {
                    i += 1;
                }
                out.push(Tok::Border(pipe));
            }
            '>' => {
                // A file descriptor number right before it (`2>`) is not a word.
                if in_word && word.chars().all(|d| d.is_ascii_digit()) {
                    word.clear();
                    in_word = false;
                } else {
                    flush(&mut word, &mut in_word, &mut out);
                }
                while i + 1 < chars.len() && chars[i + 1] == '>' {
                    i += 1;
                }
                // `>&2`, `>&1`, `>&-` copy a descriptor; `>&file` writes the file (in `deep` reading).
                let names_a_file = deep && chars.get(i + 1) == Some(&'&') && {
                    let mut j = i + 2;
                    while j < chars.len() && chars[j] == ' ' {
                        j += 1;
                    }
                    let first = chars.get(j).copied();
                    !matches!(first, None | Some('0'..='9') | Some('-') | Some('&') | Some('|') | Some(';') | Some('\n'))
                };
                if i + 1 < chars.len() && chars[i + 1] == '&' && !names_a_file {
                    i += 1;
                    while i + 1 < chars.len() && (chars[i + 1].is_ascii_digit() || chars[i + 1] == '-') {
                        i += 1;
                    }
                } else if names_a_file {
                    i += 1;
                    out.push(Tok::Redirect);
                } else {
                    if i + 1 < chars.len() && chars[i + 1] == '|' {
                        i += 1;
                    }
                    out.push(Tok::Redirect);
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
        i += 1;
    }
    flush(&mut word, &mut in_word, &mut out);
    out
}

/// The command word as compared: the file name, lower case, with no `.exe`.
pub(crate) fn command_name(word: &str) -> String {
    let name = word.replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or(&name).to_ascii_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

const SKIPPED_LEADERS: [&str; 17] = [
    "sudo", "env", "nohup", "command", "builtin", "exec", "time", "call", "start", "&", "do", "then", "else", "elif", "if", "while", "until",
];
pub(crate) const SHELLS: [&str; 8] = ["bash", "sh", "zsh", "powershell", "pwsh", "cmd", "dash", "ksh"];
const DOTNET_WRITES: [&str; 12] = [
    "io.file]::write",
    "io.file]::append",
    "io.file]::delete",
    "io.file]::move",
    "io.file]::create",
    "io.file]::open",
    "io.file]::replace",
    "io.file]::copy",
    "streamwriter",
    "filestream",
    "io.directory]::delete",
    "io.directory]::move",
];
/// The .NET calls that take a whole FOLDER away: naming a protected folder itself is enough.
const DOTNET_FOLDER_WRITES: [&str; 2] = ["io.directory]::delete", "io.directory]::move"];
/// The same writes as a METHOD of a file object:
/// `(Get-Item <file>).Delete()`, `[IO.FileInfo]::new(<file>).MoveTo(...)`. The object stands
/// in brackets, which the reader below takes for a command of its own, so these are looked
/// for in the statement as it was written (`method_call_writes_protected`).
const DOTNET_METHOD_WRITES: [&str; 6] = [".delete(", ".moveto(", ".openwrite(", ".appendtext(", ".createtext(", ".setlength("];

const MOVERS_OF_THE_WORKING_FOLDER: [&str; 6] = ["cd", "chdir", "pushd", "set-location", "sl", "push-location"];
const INTERPRETERS: &[&str] =
    &["python", "python3", "py", "pythonw", "node", "nodejs", "deno", "bun", "perl", "ruby", "php", "awk", "gawk", "lua"];
const SQL_WRITES: &[&str] =
    &["insert ", "update ", "delete ", "drop ", "alter ", "create ", "vacuum", "replace ", ".restore", ".import", ".clone", "pragma "];
/// Flags of the installer: a word `install` that carries one is THOR's program, not the Unix copy command.
const INSTALLER_FLAGS: &[&str] = &["--db", "--set-", "--topic", "--uninstall", "--register-root", "--tidy", "--copy-from", "--project"];

fn command_writes_protected(p: &Protected, command: &str, cwd: Option<&str>, depth: usize) -> bool {
    // A line continuation (backslash or backtick, then a new line) is nothing: `echo x >\<new line>file`.
    let joined = command.replace("\\\r\n", "").replace("\\\n", "").replace("`\r\n", "").replace("`\n", "");
    // The text of a heredoc that is only data (`cat > notes.txt <<EOF`) is no command.
    let joined = without_data_heredocs(&joined);
    let command = joined.as_str();
    if method_call_writes_protected(p, command, cwd) {
        return true;
    }
    // A command substitution `$(...)` and a process substitution `<(...)` are commands of their
    // own, wherever they stand: in an assignment, as an argument, inside double quotes. Every
    // body is read once, the nested ones included, so a body is judged without looking for
    // substitutions in it again: reading them again at every level made a crafted nest cost
    // the number of bodies to the fourth power.
    let nested = SUBSTITUTIONS_ARE_READ.with(|read| read.get());
    if !nested && depth < 4 && command.contains('(') {
        SUBSTITUTIONS_ARE_READ.with(|read| read.set(true));
        let writes = substitutions(command).iter().any(|inner| command_writes_protected(p, inner, cwd, depth + 1));
        SUBSTITUTIONS_ARE_READ.with(|read| read.set(false));
        if writes {
            return true;
        }
    }
    let mut segment: Vec<String> = Vec::new();
    let mut redirected = false;
    // Each command: its words, the files it redirects into, and whether it pipes into the next.
    let mut segments: Vec<(Vec<String>, Vec<String>, bool)> = Vec::new();
    let mut targets: Vec<String> = Vec::new();
    // Whether each segment began right after a `(`: `Remove-Item (Get-ChildItem <folder>)`.
    let mut opens: Vec<bool> = Vec::new();
    let mut began_open = false;
    // A PowerShell scriptblock or a shell group is commands too: `& { Add-Content <file> x }`.
    if depth < 4 && command.contains('{') && script_blocks(command).iter().any(|b| command_writes_protected(p, b, cwd, depth + 1)) {
        return true;
    }
    // `Add-Type -TypeDefinition '<C#>'`: the type's text is a program that may write a file.
    if depth < 4 && (command.to_ascii_lowercase().contains("add-type") || command.to_ascii_lowercase().contains("downloadfile")) && interp::writes_protected(p, "add-type", command, cwd, depth) {
        return true;
    }
    for tok in tokenize_with(command, true) {
        match tok {
            Tok::Word(w) => {
                if redirected {
                    targets.push(w);
                    redirected = false;
                } else {
                    segment.push(w);
                }
            }
            Tok::Redirect => redirected = true,
            Tok::Border(pipe) => {
                segments.push((std::mem::take(&mut segment), std::mem::take(&mut targets), pipe));
                opens.push(std::mem::replace(&mut began_open, false));
                redirected = false;
            }
            Tok::Open => {
                segments.push((std::mem::take(&mut segment), std::mem::take(&mut targets), false));
                opens.push(std::mem::replace(&mut began_open, true));
                redirected = false;
            }
        }
    }
    segments.push((segment, targets, false));
    opens.push(began_open);
    // The folder the command works in moves with every `cd`, so a relative path after it is read
    // against the right folder.
    let mut here: Option<String> = cwd.map(str::to_string);
    for (at, (words, redirects, _)) in segments.iter().enumerate() {
        if redirects.iter().any(|t| p.protects(t, here.as_deref())) {
            return true;
        }
        if segment_writes_protected(p, words, here.as_deref(), depth, command) {
            return true;
        }
        if segments[at].2 && depth < 4 && feeds_a_shell(words, segments.get(at + 1).map(|s| &s.0[..])) {
            // `printf 'rm <file>' | sh`: what is printed is a command the shell then runs.
            let text = if words.len() == 1 { words[0].clone() } else { leader_of(words).map(|(_, rest)| rest.join(" ")).unwrap_or_default() };
            let text = text.replace("\\n", "\n");
            if command_writes_protected(p, &text, here.as_deref(), depth + 1) {
                return true;
            }
        }
        if at > 0 && segments[at - 1].2 && consumes_a_listing(words) && lists_protected(p, &segments, at, here.as_deref()) {
            return true;
        }
        // `Remove-Item (Get-ChildItem <folder>)`: the listing in the brackets is what is removed.
        if opens.get(at + 1).copied().unwrap_or(false) && consumes_a_listing(words) && segments.get(at + 1).is_some_and(|next| lister_reaches_protected(p, &next.0, here.as_deref())) {
            return true;
        }
        // `echo <file> | xargs rm`: xargs puts what it reads at the end of the command it runs.
        if at > 0 && segments[at - 1].2 && depth < 4 {
            if let (Some((printer, literal)), Some((runner, inner))) = (leader_of(&segments[at - 1].0), leader_of(words)) {
                if runner == "xargs" && matches!(printer.as_str(), "echo" | "printf" | "write-output") {
                    let leader_at = words.len() - inner.len() - 1;
                    let i = model::shell::skip_wrapper("xargs", words, leader_at);
                    if i < words.len() {
                        let mut synthetic: Vec<String> = words[i..].to_vec();
                        synthetic.extend(literal.iter().cloned());
                        if segment_writes_protected(p, &synthetic, here.as_deref(), depth + 1, command) {
                            return true;
                        }
                    }
                }
            }
        }
        if let Some((name, rest)) = leader_of(words) {
            // `cmd /c cd /d <folder> & ...` moves the folder of what follows it on the line.
            let quoted_inner: Vec<String>;
            let (name, rest) = match (name.as_str(), rest.iter().position(|w| matches!(w.to_ascii_lowercase().as_str(), "/c" | "/k"))) {
                ("cmd", Some(i)) => {
                    // `cmd /c "cd /d x"`: the quoted program is one word; read it as words.
                    quoted_inner = rest[i + 1..].iter().flat_map(|w| w.split_whitespace().map(str::to_string).collect::<Vec<_>>()).collect();
                    leader_of(&quoted_inner).unwrap_or((name, rest))
                }
                _ => (name, rest),
            };
            if MOVERS_OF_THE_WORKING_FOLDER.contains(&name.as_str()) {
                let target = rest.iter().find(|w| !w.starts_with('-') && !(w.starts_with('/') && w.len() <= 3));
                // A bare `cd` and `cd ~` go to the home folder.
                let home_move = matches!(name.as_str(), "cd" | "chdir" | "set-location" | "sl") && target.is_none_or(|t| t == "~");
                if home_move {
                    if let Some((_, home)) = p.vars.iter().find(|(n, _)| n == "userprofile" || n == "home") {
                        here = Some(home.clone());
                    }
                } else if let Some(target) = target.filter(|t| !t.starts_with('$') && !t.starts_with('%')) {
                    let moved = p.resolve(target, here.as_deref());
                    if is_absolute(&moved) {
                        here = Some(moved);
                    }
                }
            }
        }
    }
    false
}

/// The commands inside every `$( ... )`, `<( ... )` and `>( ... )` of `command`, nested ones
/// included, as texts of their own. A shell runs them wherever they stand, also inside double
/// quotes; inside single quotes they are plain text. The word tokenizer keeps `$(` glued to the
/// word around it, so `x=$(echo {} >> <file>)` and `echo "$(rm <file>)"` must be read as a
/// write.
///
/// Bounded, and never by calling itself: a crafted nest of thousands of `$(` must cost a moment
/// and can never crash the hook. At most `SUBSTITUTIONS_READ` bodies are read, nested at most
/// `SUBSTITUTION_LEVELS` deep; what lies beyond is read by the levels that are.
///
/// This is not `model::shell`'s lexer on purpose: that one reads a command into parsed segments
/// (words, redirects, unit text), while this guard judges each body as TEXT of its own with its
/// own tokenizer (`command_writes_protected` runs again on it), and needs bodies the lexer never
/// hands out as text. `without_data_heredocs` differs the same way: it hands back the command
/// text with the data-only heredoc bodies cut out and an `xargs` heredoc rewritten as a pipe,
/// where the lexer attaches a body to the command that declared it.
fn substitutions(command: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut waiting: Vec<(String, usize)> = vec![(command.to_string(), 0)];
    while let Some((text, level)) = waiting.pop() {
        for inner in outer_substitutions(&text) {
            if found.len() >= SUBSTITUTIONS_READ {
                return found;
            }
            if level + 1 < SUBSTITUTION_LEVELS && inner.contains('(') {
                waiting.push((inner.clone(), level + 1));
            }
            found.push(inner);
        }
    }
    found
}

/// How many substitution bodies one command is read for, and how deep they may nest.
const SUBSTITUTIONS_READ: usize = 64;
const SUBSTITUTION_LEVELS: usize = 12;

thread_local! {
    /// Set while the bodies of a command's substitutions are being judged: they were all read
    /// from the command they stand in, so none of them is searched for substitutions again.
    static SUBSTITUTIONS_ARE_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The substitutions of `command` that are not inside another one.
fn outer_substitutions(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    let mut found = Vec::new();
    let mut single = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && !single {
            i += 2;
            continue;
        }
        if c == '\'' {
            single = !single;
        } else if !single && matches!(c, '$' | '<' | '>') && chars.get(i + 1) == Some(&'(') && chars.get(i + 2) != Some(&'(') {
            // The matching `)`: brackets and quotes inside are stepped over.
            let (mut depth, mut j) = (0usize, i + 1);
            let mut quote: Option<char> = None;
            while j < chars.len() {
                match quote {
                    Some(q) => {
                        if chars[j] == '\\' && q == '"' {
                            j += 1;
                        } else if chars[j] == q {
                            quote = None;
                        }
                    }
                    None if chars[j] == '\'' || chars[j] == '"' => quote = Some(chars[j]),
                    None if chars[j] == '(' => depth += 1,
                    None if chars[j] == ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    None => {}
                }
                j += 1;
            }
            let inner: String = chars[i + 2..j.min(chars.len())].iter().collect();
            if !inner.trim().is_empty() {
                found.push(inner);
            }
            // Go on inside it too: a `'` in there must not flip the quote state out here.
            i = j;
        }
        i += 1;
    }
    found
}

/// Commands whose heredoc text is run or is a list of arguments, not data.
const READS_A_HEREDOC_AS_COMMANDS: [&str; 4] = ["xargs", "parallel", "sqlite3", "psql"];

/// `command` without the text of every heredoc that is only data. `cat > notes.txt <<'EOF'`
/// hands its lines to `cat` as text: a line in there that looks like a write is not one, and
/// reading it as one would refuse harmless notes and tests about THOR itself.
/// A heredoc that feeds a shell, an interpreter or `xargs` is kept: there the lines are run.
/// The command line itself, with its redirects, is always kept.
fn without_data_heredocs(command: &str) -> String {
    if !command.contains("<<") {
        return command.to_string();
    }
    let lines: Vec<&str> = command.split('\n').collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        out.push(line.to_string());
        i += 1;
        let Some(at) = line.find("<<").filter(|at| !line[*at..].starts_with("<<<")) else { continue };
        let after = line[at + 2..].trim_start_matches('-').trim_start();
        let word: String = after.chars().take_while(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | '&' | '>' | '<' | ')')).collect();
        let delimiter = word.trim_matches(|c| c == '\'' || c == '"' || c == '\\');
        if delimiter.is_empty() || !delimiter.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        // The command this heredoc is the input of: the last command before the `<<`.
        let before = &line[..at];
        let own = before.rsplit([';', '|', '&', '(']).next().unwrap_or(before);
        let words: Vec<String> = own.split_whitespace().map(str::to_string).collect();
        let runs_it = leader_of(&words).is_some_and(|(name, _)| {
            SHELLS.contains(&name.as_str()) || INTERPRETERS.contains(&name.as_str()) || READS_A_HEREDOC_AS_COMMANDS.contains(&name.as_str())
        });
        let end = lines[i..].iter().position(|l| l.trim_end_matches('\r').trim_start_matches('\t') == delimiter);
        // `xargs rm <<EOF` takes the words of the heredoc as its arguments, as `echo <words> | xargs
        // rm` does: the line is rewritten to that form, so one branch reads both.
        if let (Some(end), Some(("xargs", _))) = (end, leader_of(&words).as_ref().map(|(n, r)| (n.as_str(), r))) {
            let body = lines[i..i + end].iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
            let lead = line[at + 2..].len() - after.len();
            let tail = line.get(at + 2 + lead + word.len()..).unwrap_or("");
            let own_start = before.len() - own.len();
            if let Some(last) = out.last_mut() {
                *last = format!("{}echo {} | {}{}", &before[..own_start], body, own.trim_start(), tail);
            }
            i += end + 1;
            continue;
        }
        // Data: its lines are left out, the closing line too. Run as commands, or never closed:
        // everything stays.
        if let (false, Some(end)) = (runs_it, end) {
            i += end + 1;
        }
    }
    out.join("\n")
}

/// The bodies of the unquoted `{ ... }` blocks of a command that hold a space: a PowerShell
/// scriptblock, a shell group. A brace expression (`{a,b}`), `${x}` and `@{ }` are not blocks.
pub(crate) fn script_blocks(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    let mut blocks = Vec::new();
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
            }
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == '`' => i += 1,
            None if c == '{' && (i == 0 || matches!(chars[i - 1], ' ' | '\t' | '\n' | '&' | '(' | ';' | '|')) => {
                let (mut depth, mut j) = (0usize, i);
                let mut inner: Option<char> = None;
                while j < chars.len() {
                    match inner {
                        Some(q) => {
                            if chars[j] == q {
                                inner = None;
                            }
                        }
                        None if chars[j] == '\'' || chars[j] == '"' => inner = Some(chars[j]),
                        None if chars[j] == '{' => depth += 1,
                        None if chars[j] == '}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        None => {}
                    }
                    j += 1;
                }
                let body: String = chars[i + 1..j.min(chars.len())].iter().collect();
                if body.contains(char::is_whitespace) {
                    blocks.push(body);
                }
            }
            None => {}
        }
        i += 1;
    }
    blocks
}

/// Whether a command that prints text is piped into a shell that reads it as a script: `printf
/// 'rm x' | sh`, `echo ... | bash`, `Write-Output ... | iex`.
fn feeds_a_shell(words: &[String], next: Option<&[String]>) -> bool {
    let (Some((printer, _)), Some(next)) = (leader_of(words), next) else { return false };
    // A string in a pipeline (`'Remove-Item x' | powershell`) prints itself.
    let a_string = words.len() == 1 && words[0].contains(' ');
    if !a_string && !matches!(printer.as_str(), "printf" | "echo" | "write-output" | "write-host" | "cat") {
        return false;
    }
    let Some((reader, rest)) = leader_of(next) else { return false };
    if matches!(reader.as_str(), "iex" | "invoke-expression") {
        return rest.is_empty();
    }
    SHELLS.contains(&reader.as_str()) && !rest.iter().any(|w| matches!(w.to_ascii_lowercase().as_str(), "-c" | "-command" | "/c" | "-file"))
}

const REMOVERS: [&str; 9] = ["rm", "del", "erase", "rmdir", "rd", "remove-item", "ri", "unlink", "shred"];
/// Commands that list files and print their names, so what follows the pipe can act on them.
const LISTERS: [&str; 8] = ["gci", "dir", "ls", "get-childitem", "get-item", "gi", "find", "fd"];

/// Whether a command in a pipeline, or a command followed by `(` and a listing, removes or writes
/// the files whose names it is fed: `Remove-Item` or `rm` with no path of its own, `xargs rm`,
/// `ForEach-Object { Remove-Item $_ }`, `Set-Content` or `Out-File` with no path.
fn consumes_a_listing(words: &[String]) -> bool {
    let Some((name, rest)) = leader_of(words) else { return false };
    let no_path = |skip_values: bool| {
        let mut skip = false;
        !rest.iter().any(|w| {
            if skip {
                skip = false;
                return false;
            }
            if skip_values && matches!(w.to_ascii_lowercase().as_str(), "-value" | "-inputobject") {
                skip = true;
                return false;
            }
            !w.starts_with('-') && !(w.starts_with('/') && w.len() <= 3)
        })
    };
    if REMOVERS.contains(&name.as_str()) {
        return no_path(false);
    }
    if matches!(name.as_str(), "set-content" | "sc" | "add-content" | "ac" | "clear-content" | "clc" | "out-file") {
        return no_path(true);
    }
    matches!(name.as_str(), "xargs" | "foreach-object" | "foreach" | "%") && rest.iter().any(|w| REMOVERS.contains(&command_name(w).as_str()))
}

/// Whether the command that feeds the removal at `at` lists a protected folder. Whatever stands
/// between the listing and the removal (`Where-Object`, `Select-Object`, a `-Filter`) does not make
/// it safe: the filter is not read.
fn lists_protected(p: &Protected, segments: &[(Vec<String>, Vec<String>, bool)], at: usize, cwd: Option<&str>) -> bool {
    let mut j = at;
    while j > 0 && segments[j - 1].2 {
        j -= 1;
        let words = &segments[j].0;
        let Some((name, _)) = leader_of(words) else { continue };
        if LISTERS.contains(&name.as_str()) && lister_reaches_protected(p, words, cwd) {
            return true;
        }
    }
    false
}

/// A `Get-ChildItem <store>`, `ls <store>/*`, `find <store>`: the folder (or a wildcard that could
/// cover its state files) named, with no `-Filter`, `-Include` or `-name` that rules them out.
fn lister_reaches_protected(p: &Protected, words: &[String], cwd: Option<&str>) -> bool {
    let words = forms::split_colon_params(words);
    let Some((name, rest)) = leader_of(&words) else { return false };
    let recursive = matches!(name.as_str(), "find" | "fd") || rest.iter().any(|w| w.to_ascii_lowercase().starts_with("-rec") || w.eq_ignore_ascii_case("-r"));
    rest.iter().any(|w| {
        if w.starts_with('-') {
            return false;
        }
        let path = p.resolve(w, cwd);
        // A folder that holds a protected one is reached too, when the listing goes down into it.
        let above = recursive && !path.is_empty() && is_absolute(&path) && p.protected_dirs().iter().any(|d| d.starts_with(&format!("{path}/")));
        !path.is_empty() && (p.touches_dir(w, cwd) || p.protects(w, cwd) || p.wildcard_removes_protected(&path) || above)
    })
}

/// The command word of a segment (after `sudo`, `env`, assignments and the like) and what follows it.
pub(crate) fn leader_of(words: &[String]) -> Option<(String, &[String])> {
    let mut at = 0;
    while at < words.len() {
        let name = command_name(&words[at]);
        let is_assignment = words[at].contains('=') && !words[at].starts_with('-') && !words[at].contains('/') && !words[at].contains('\\');
        if SKIPPED_LEADERS.contains(&name.as_str()) || is_assignment {
            at += 1;
        } else {
            break;
        }
    }
    let leader = words.get(at)?;
    Some((command_name(leader), &words[at + 1..]))
}

fn base_name(path: &str) -> String {
    let path = path.replace('\\', "/");
    path.trim_end_matches('/').rsplit('/').next().unwrap_or("").to_string()
}

/// Whether copying or moving `sources` to `dest` writes a protected file: either `dest` is one, or
/// it is a folder that would receive a file with the name of one.
fn dest_receives(p: &Protected, dest: &str, sources: &[&String], cwd: Option<&str>) -> bool {
    if p.protects(dest, cwd) {
        return true;
    }
    let folder = dest.trim_end_matches(['/', '\\']);
    // A file copied INTO a folder takes the name of its source; only the folder's place matters here,
    // a locked file name does not (copying the record file somewhere else is a read).
    sources.iter().any(|s| p.protects_by_place(&format!("{folder}/{}", base_name(s)), cwd))
}

fn segment_writes_protected(p: &Protected, words: &[String], cwd: Option<&str>, depth: usize, source: &str) -> bool {
    // PowerShell's `-Path:C:\x` is the two words `-Path` and `C:\x`.
    let normalized = forms::split_colon_params(words);
    let words: &[String] = &normalized;
    let Some((name, rest)) = leader_of(words) else { return false };
    let at = words.len() - rest.len() - 1;
    let is_windows_copier = matches!(name.as_str(), "xcopy" | "robocopy");
    let flag = |w: &String| {
        w.starts_with('-')
            || (w.starts_with('/') && w.len() <= 3 && !w.contains('.'))
            || (is_windows_copier && w.starts_with('/') && !w[1..].contains(['/', '\\', '.']))
    };
    let positionals: Vec<&String> = rest.iter().filter(|w| !flag(w)).collect();
    let any = |items: &[&String]| items.iter().any(|w| p.protects(w, cwd));
    let after_flag = |names: &[&str]| -> Vec<&String> {
        let mut found = Vec::new();
        for (i, w) in rest.iter().enumerate() {
            let lower = w.to_ascii_lowercase();
            if names.contains(&lower.as_str()) {
                if let Some(next) = rest.get(i + 1) {
                    found.push(next);
                }
            }
        }
        found
    };
    // Like `after_flag`, but a flag in `exact` is compared with its case (`cp -t dir` is not `cp -T`).
    let after_exact = |exact: &[&str], insensitive: &[&str]| -> Vec<&String> {
        let mut found = Vec::new();
        for (i, w) in rest.iter().enumerate() {
            if exact.contains(&w.as_str()) || insensitive.contains(&w.to_ascii_lowercase().as_str()) {
                if let Some(next) = rest.get(i + 1) {
                    found.push(next);
                }
            }
        }
        found
    };
    let has_flag = |names: &[&str]| rest.iter().any(|w| names.contains(&w.to_ascii_lowercase().as_str()));
    match name.as_str() {
        n if SHELLS.contains(&n) => {
            // `bash -c '...'`, `powershell -Command "..."`: read the quoted program too.
            // `cmd /c mklink ...` and `bash -c cp ...` carry the command as plain words.
            let inline = rest
                .iter()
                .position(|w| matches!(w.to_ascii_lowercase().as_str(), "/c" | "/k" | "-c" | "-lc" | "-command" | "-c:"))
                .is_some_and(|i| segment_writes_protected(p, &rest[i + 1..], cwd, depth + 1, source));
            // `powershell -EncodedCommand <base64>`: the program is hidden in the text.
            let encoded = matches!(n, "powershell" | "pwsh")
                && rest.iter().enumerate().any(|(i, w)| {
                    forms::is_encoded_command_flag(w)
                        && rest.get(i + 1).and_then(|payload| forms::decode_encoded_command(payload)).is_some_and(|program| command_writes_protected(p, &program, cwd, depth + 1))
                });
            depth < 3 && (inline || encoded || rest.iter().any(|w| w.contains(' ') && command_writes_protected(p, w, cwd, depth + 1)))
        }
        "iex" | "invoke-expression" => depth < 3 && command_writes_protected(p, &rest.join(" "), cwd, depth + 1),
        "rm" | "del" | "erase" | "rmdir" | "rd" | "remove-item" | "ri" | "unlink" | "shred" => {
            positionals.iter().any(|w| p.removal_protects(w, cwd))
        }
        "tee" | "truncate" | "touch" | "tee-object" | "export-csv" | "export-clixml" | "export-alias" => any(&positionals),
        "mv" | "move" | "move-item" | "mi" | "rename-item" | "ren" | "rename" | "rni" => {
            // The source is removed and the destination is written.
            let named = after_flag(&["-destination"]);
            let (sources, dest): (Vec<&String>, Option<&String>) = match (named.first(), positionals.split_last()) {
                (Some(d), _) => (positionals.iter().copied().filter(|w| w != d).collect(), Some(*d)),
                (None, Some((last, init))) => (init.to_vec(), Some(*last)),
                (None, None) => (Vec::new(), None),
            };
            positionals.iter().any(|w| p.removal_protects(w, cwd)) || dest.is_some_and(|d| dest_receives(p, d, &sources, cwd))
        }
        "set-content" | "sc" | "add-content" | "ac" | "clear-content" | "clc" | "out-file" => {
            // The text being written (`-Value`) is data, not a target.
            let mut targets = Vec::new();
            let mut skip = false;
            for w in rest {
                if skip {
                    skip = false;
                } else if matches!(w.to_ascii_lowercase().as_str(), "-value" | "-inputobject") {
                    skip = true;
                } else if !flag(w) {
                    targets.push(w);
                }
            }
            any(&targets)
        }
        "cp" | "copy" | "copy-item" | "cpi" | "xcopy" | "robocopy" | "rsync" => {
            // Only the DESTINATION is written: the one named by -Destination or -t, else the last
            // (the second for xcopy and robocopy). A folder that receives a file named like a
            // protected one counts; so does a whole tree copied into a protected folder.
            let named = after_exact(&["-t", "--target-directory"], &["-destination"]);
            let (sources, dest): (Vec<&String>, Option<&String>) = match named.first() {
                Some(d) => (positionals.iter().copied().filter(|w| w != d).collect(), Some(*d)),
                None if is_windows_copier => (positionals.iter().take(1).copied().collect(), positionals.get(1).copied()),
                None => match positionals.split_last() {
                    Some((last, init)) => (init.to_vec(), Some(*last)),
                    None => (Vec::new(), None),
                },
            };
            let whole_tree = is_windows_copier
                || name == "rsync"
                || rest.iter().any(|w| {
                    let l = w.to_ascii_lowercase();
                    matches!(l.as_str(), "-r" | "--recursive" | "-a" | "--archive") || l.starts_with("-rec") || (l.starts_with('-') && !l.starts_with("--") && l[1..].contains(['r', 'a']) && l.len() <= 4 && name == "cp")
                });
            // `cp -l` and `cp -s` make a hard or symbolic link to the source: a way in later.
            // `robocopy <folder> x /MOVE` takes the files out of the source: that deletes them there.
            let moves = name == "robocopy" && has_flag(&["/move", "/mov"]);
            if moves && sources.iter().any(|s| p.removal_protects(s, cwd) || p.touches_dir(s, cwd)) {
                return true;
            }
            let linking = name == "cp"
                && rest.iter().any(|w| matches!(w.as_str(), "--link" | "--symbolic-link") || (w.starts_with('-') && !w.starts_with("--") && w[1..].contains(['l', 's'])));
            (linking && sources.iter().any(|s| p.protects(s, cwd) || p.touches_dir(s, cwd)))
                || dest.is_some_and(|d| dest_receives(p, d, &sources, cwd) || (whole_tree && p.receives_tree(d, cwd)))
        }
        "install" if is_the_unix_install(&words[at], rest) => {
            let named = after_exact(&["-t", "--target-directory"], &[]);
            let (sources, dest): (Vec<&String>, Option<&String>) = match named.first() {
                Some(d) => (positionals.iter().copied().filter(|w| w != d).collect(), Some(*d)),
                None => match positionals.split_last() {
                    Some((last, init)) => (init.to_vec(), Some(*last)),
                    None => (Vec::new(), None),
                },
            };
            dest.is_some_and(|d| dest_receives(p, d, &sources, cwd))
        }
        "dd" => rest.iter().any(|w| w.to_ascii_lowercase().strip_prefix("of=").is_some_and(|v| p.protects(v, cwd))),
        "curl" => {
            // `-o f`, `-sSLo f`, `-of`, `--output f`, `--output=f`, PowerShell's `-OutFile f`.
            let targets = after_flag(&["-o", "--output", "-outfile"]);
            let direct = rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd)));
            let clustered = forms::cluster_values(rest, &['o']).iter().any(|(_, v)| p.protects(v, cwd));
            direct || clustered || any(&targets) || after_flag(&["--output-dir"]).iter().any(|w| p.touches_dir(w, cwd))
        }
        "wget" => {
            let direct = rest.iter().any(|w| w.strip_prefix("--output-document=").is_some_and(|v| p.protects(v, cwd)));
            let clustered = forms::cluster_values(rest, &['O', 'o']).iter().any(|(_, v)| p.protects(v, cwd));
            let folders = forms::cluster_values(rest, &['P']).iter().any(|(_, v)| p.touches_dir(v, cwd));
            direct
                || clustered
                || folders
                || any(&after_flag(&["-o", "--output-document", "--output-file", "-outfile"]))
                || after_flag(&["-p", "--directory-prefix"]).iter().any(|w| p.touches_dir(w, cwd))
        }
        // `-OutFile` and its short forms (`-o`, `-out`, `-outf`...).
        "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm" | "start-bitstransfer" => {
            let named = rest.iter().enumerate().filter(|(_, w)| {
                let l = w.to_ascii_lowercase();
                l == "-o" || l == "-destination" || (l.len() >= 3 && "-outfile".starts_with(l.as_str()))
            });
            // `Start-BitsTransfer <source> <destination>`: the second position is the destination.
            let by_position = name == "start-bitstransfer" && positionals.get(1).is_some_and(|d| p.protects(d, cwd));
            by_position || named.filter_map(|(i, _)| rest.get(i + 1)).any(|w| p.protects(w, cwd))
        }
        "start-transcript" => any(&after_flag(&["-path", "-literalpath", "-outputdirectory"])),
        "sponge" | "script" => any(&positionals),
        "uniq" | "split" => positionals.get(1).is_some_and(|a| p.protects(a, cwd)),
        "ssh" => any(&after_exact(&["-E"], &[])),
        "fsutil" => positionals.iter().any(|w| p.protects(w, cwd) || p.touches_dir(w, cwd)),
        "patch" => any(&positionals) || any(&after_flag(&["-o", "--output"])) || rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd))),
        "sort" => any(&after_flag(&["-o", "--output"])) || rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd))),
        "pandoc" | "gpg" | "gpg2" => any(&after_flag(&["-o", "--output"])) || rest.iter().any(|w| w.strip_prefix("--output=").is_some_and(|v| p.protects(v, cwd))),
        "openssl" => any(&after_flag(&["-out"])),
        "zip" => positionals.first().is_some_and(|a| p.protects(a, cwd)),
        "ed" | "red" | "ex" => any(&positionals),
        "vi" | "vim" | "nvim" | "view" => has_flag(&["-es", "-s", "-e"]) && any(&positionals),
        "expand" => positionals.len() >= 2 && positionals.last().is_some_and(|d| p.protects(d, cwd) || p.receives_tree(d, cwd)),
        "makecab" => positionals.get(1).is_some_and(|d| p.protects(d, cwd)),
        // `forfiles /p <folder> /c "cmd /c del @file"`: a command run on every file of the folder.
        "forfiles" => {
            let command = after_flag(&["/c"]).first().map(|c| c.to_ascii_lowercase()).unwrap_or_default();
            let folder = after_flag(&["/p"]).first().map(|f| f.to_string()).or_else(|| cwd.map(str::to_string));
            let writes = ["del", "erase", "rd ", "rmdir", "move", "ren ", "rename", "copy", "xcopy", "robocopy", "type", ">"].iter().any(|m| command.contains(m));
            (writes && folder.is_some_and(|f| p.touches_dir(&f, cwd) || p.removal_protects(&f, cwd)))
                || (depth < 3 && !command.is_empty() && command_writes_protected(p, &command, cwd, depth + 1))
        }
        "busybox" => depth < 3 && segment_writes_protected(p, rest, cwd, depth + 1, source),
        // A program that only carries another along (`xargs rm`, `timeout 5 cp`): the command it runs.
        n if model::shell::WRAPPER_PROGRAMS.contains(&n) => {
            let i = model::shell::skip_wrapper(n, words, at);
            depth < 3 && i < words.len() && segment_writes_protected(p, &words[i..], cwd, depth + 1, source)
        }
        // Only the forms that write a file: `-hashfile` and `-dump` only read.
        "certutil" => {
            let writes = ["-urlcache", "-decode", "-decodehex", "-encode", "-encodehex", "-split", "-verifyctl"].iter().any(|f| has_flag(&[f]));
            writes && rest.iter().any(|w| p.protects(w, cwd))
        }
        "bitsadmin" => has_flag(&["/transfer", "/addfile"]) && rest.iter().any(|w| p.protects(w, cwd)),
        "sed" => {
            let in_place = rest.iter().any(|w| {
                w.starts_with("--in-place") || (w.starts_with('-') && !w.starts_with("--") && w.len() > 1 && w[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') && w[1..].contains('i'))
            });
            (in_place && any(&positionals)) || rest.iter().any(|w| sed_script_writes_protected(p, w, cwd))
        }
        "find" => {
            // `find <store> -delete` and `find <store> -exec rm {} ;`, unless `-name` rules out state files.
            let paths: Vec<&String> = rest.iter().take_while(|w| !w.starts_with('-') && !matches!(w.as_str(), "(" | "!")).collect();
            let deletes = rest.iter().enumerate().any(|(i, w)| {
                w == "-delete"
                    || (matches!(w.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir")
                        && rest.get(i + 1).is_some_and(|c| REMOVERS.contains(&command_name(c).as_str()) || matches!(command_name(c).as_str(), "mv" | "truncate")))
            });
            let names: Vec<String> = after_flag(&["-name", "-iname"]).iter().map(|n| n.to_ascii_lowercase()).collect();
            let could_match = |f: &String| p.pattern_could_match_state(f);
            let ruled_out = !names.is_empty() && !names.iter().any(could_match);
            let prints_to = rest.iter().enumerate().any(|(i, w)| {
                matches!(w.as_str(), "-fprint" | "-fprint0" | "-fprintf" | "-fls") && rest.get(i + 1).is_some_and(|f| p.protects(f, cwd))
            });
            prints_to || (deletes && !ruled_out && paths.iter().any(|w| p.touches_dir(w, cwd) || p.removal_protects(w, cwd)))
        }
        "tar" => {
            let letters_c = rest.first().is_some_and(|w| !w.starts_with('-') && w.chars().all(|c| c.is_ascii_alphabetic()) && w.contains(['c', 'r', 'u']) && !w.contains('x'));
            let letters_x = rest.first().is_some_and(|w| !w.starts_with('-') && w.chars().all(|c| c.is_ascii_alphabetic()) && w.contains('x'));
            let extracts = letters_x
                || rest.iter().any(|w| w == "--extract" || w == "--get" || (w.starts_with('-') && !w.starts_with("--") && w.contains('x')));
            let dirs = forms::cluster_values(rest, &['C']);
            let long = rest.iter().filter_map(|w| w.strip_prefix("--directory=")).chain(after_flag(&["--directory"]).into_iter().map(String::as_str));
            let creates = letters_c || rest.iter().any(|w| matches!(w.as_str(), "--create" | "--append" | "--update") || (w.starts_with('-') && !w.starts_with("--") && w[1..].contains(['c', 'r', 'u']) && !w[1..].contains('x')));
            let old_style = if letters_c && rest[0].contains('f') { rest.get(1).cloned() } else { None };
            if creates && !extracts && old_style.is_some_and(|a| p.protects(&a, cwd)) {
                return true;
            }
            let archive = forms::cluster_values(rest, &['f']).into_iter().map(|(_, v)| v).chain(rest.iter().filter_map(|w| w.strip_prefix("--file=")).map(str::to_string)).chain(after_flag(&["--file"]).into_iter().cloned());
            if creates && !extracts && archive.into_iter().any(|a| p.protects(&a, cwd)) {
                return true;
            }
            extracts && (dirs.iter().any(|(_, d)| p.receives_tree(d, cwd)) || long.into_iter().any(|d| p.receives_tree(d, cwd)))
        }
        "unzip" => forms::cluster_values(rest, &['d']).iter().any(|(_, d)| p.receives_tree(d, cwd)),
        "7z" | "7za" | "7zr" => match rest.first().map(String::as_str) {
            Some("x") | Some("e") => rest.iter().any(|w| w.strip_prefix("-o").is_some_and(|d| !d.is_empty() && p.receives_tree(d, cwd))),
            // `7z a <archive> files`: the archive is written.
            Some("a") | Some("u") | Some("d") => positionals.get(1).is_some_and(|a| p.protects(a, cwd)),
            _ => false,
        },
        "expand-archive" => {
            let dest = after_flag(&["-destinationpath"]);
            let dest: Vec<&String> = if dest.is_empty() { positionals.iter().skip(1).copied().collect() } else { dest };
            dest.iter().any(|d| p.receives_tree(d, cwd))
        }
        "compress-archive" => any(&after_flag(&["-destinationpath"])),
        "git" => git_writes_protected(p, rest, &positionals, cwd),
        // A link, a junction or a hard link to a protected folder opens it up to every later write.
        "ln" | "mklink" => positionals.iter().any(|w| p.touches_dir(w, cwd)),
        "sqlite3" => {
            let whole = words[at..].join(" ").to_ascii_lowercase();
            let dot_writes = [".output", ".once", ".backup", ".save", ".log", ".excel", ".recover"].iter().any(|m| whole.contains(m));
            (p.mentions_any(&whole) || p.mentions_a_locked_file(&whole)) && (SQL_WRITES.iter().any(|m| whole.contains(m)) || dot_writes)
        }
        n if INTERPRETERS.contains(&n) => {
            // `perl -pi -e ... <protected>` edits the file in place.
            let in_place = matches!(n, "perl" | "ruby")
                && rest.iter().any(|w| w.starts_with('-') && !w.starts_with("--") && w.contains('i'))
                && positionals.iter().any(|w| p.protects(w, cwd));
            // `gawk -i inplace '...' <protected>` and `awk '{print > FILENAME}' <protected>`.
            let awk_in_place = matches!(n, "awk" | "gawk")
                && rest.windows(2).any(|w| w[0] == "-i" && w[1].eq_ignore_ascii_case("inplace") || w[0].eq_ignore_ascii_case("-iinplace"))
                && positionals.iter().any(|w| p.protects(w, cwd));
            let awk_to_its_input = matches!(n, "awk" | "gawk") && source.contains("FILENAME") && positionals.iter().any(|w| p.protects(w, cwd));
            in_place || awk_in_place || awk_to_its_input || interp::writes_protected(p, n, source, cwd, depth)
        }
        _ => {
            // A one-line .NET or `New-Item` write names its target inside a longer argument.
            let whole = words[at..].join(" ").to_ascii_lowercase();
            let links = ["symboliclink", "junction", "hardlink"].iter().any(|m| whole.contains(m));
            let text = words[at..].join(" ");
            let folders = DOTNET_FOLDER_WRITES.iter().any(|m| whole.contains(m));
            (DOTNET_WRITES.iter().any(|m| whole.contains(m) && !dotnet_call_only_reads(p, m, &text, cwd))
                || matches!(name.as_str(), "new-item" | "ni" | "set-item" | "si"))
                && (p.names_any(&words[at..].join(" "))
                    || (p.mentions_a_locked_file(&whole) && p.mention_in_lock_folder(&whole, cwd))
                    || ((links || folders) && p.mentions_any(&whole)))
        }
    }
}

/// Whether every call of the .NET method `method` (one of `DOTNET_WRITES`, lower case) in `text`
/// only READS the protected file it names. Two do: `[IO.File]::OpenRead(...)` and `OpenText(...)`
/// open a file for reading, and `[IO.File]::Copy(<from>, <to>)` changes only `<to>`, so a copy
/// of the memory to another folder is a read. Neither is a write: copying a protected file elsewhere stays free.
fn dotnet_call_only_reads(p: &Protected, method: &str, text: &str, cwd: Option<&str>) -> bool {
    let lower = text.to_ascii_lowercase();
    match method {
        "io.file]::open" => lower.match_indices(method).all(|(at, m)| {
            let after = &lower[at + m.len()..];
            after.starts_with("read") || after.starts_with("text")
        }),
        "io.file]::copy" => lower.match_indices(method).all(|(at, m)| {
            let Some(open) = text[at + m.len()..].find('(') else { return false };
            let parts = call_arguments(&text[at + m.len() + open + 1..]);
            // Only a call whose destination is read and is no protected file is a read.
            parts.len() >= 2 && is_a_plain_path_elsewhere(p, &parts[1], cwd)
        }),
        _ => false,
    }
}

/// Whether a statement of `command` calls a writing METHOD on a protected file:
/// `(Get-Item <file>).Delete()`, `[IO.FileInfo]::new(<file>).MoveTo(<to>)`, and
/// `<object>.CopyTo(<to>)` when `<to>` is a protected file or, with a protected file as the
/// object, cannot be read. A copy of a protected file to another folder stays free.
/// An object kept in a variable or handed through a pipe is read as well (`$f = Get-Item <file>; $f.Delete()`,
/// `Get-Item <file> | ForEach-Object { $_.Delete() }`): the statement that names the file is paired with the call.
fn method_call_writes_protected(p: &Protected, command: &str, cwd: Option<&str>) -> bool {
    let lower = command.to_ascii_lowercase();
    if !lower.contains('.') || !lower.contains('(') {
        return false;
    }
    // What stands before the call in its own statement: the object the method is called on.
    let object_at = |at: usize| {
        let start = command[..at].rfind(['\n', ';', '|', '&']).map_or(0, |i| i + 1);
        &command[start..at]
    };
    let names_protected = |text: &str| {
        let folded = text.to_ascii_lowercase();
        p.names_any(text) || (p.mentions_a_locked_file(&folded) && p.mention_in_lock_folder(&folded, cwd))
    };
    for method in DOTNET_METHOD_WRITES {
        if lower.match_indices(method).any(|(at, _)| names_protected(object_at(at))) {
            return true;
        }
    }
    if lower.match_indices(".copyto(").any(|(at, m)| {
        let parts = call_arguments(&command[at + m.len()..]);
        let to = parts.first().map(|t| t.trim()).unwrap_or("");
        p.protects(to, cwd) || (names_protected(object_at(at)) && !is_a_plain_path_elsewhere(p, to, cwd))
    }) {
        return true;
    }
    // The object kept in a variable (`$f = Get-Item <file>; $f.Delete()`) or handed through a pipe
    // (`Get-Item <file> | ForEach-Object { $_.Delete() }`): its statement names the file, the call
    // that writes does not.
    let statements = split_statements(command);
    let held: Vec<String> = statements.iter().filter_map(|s| variable_holding_a_file(s, &names_protected)).collect();
    let calls_on = |holder: &str, text: &str| {
        let writes = DOTNET_METHOD_WRITES.iter().any(|m| text.contains(&format!("{holder}{m}")));
        let copies = text.match_indices(&format!("{holder}.copyto(")).any(|(at, m)| {
            let parts = call_arguments(&text[at + m.len()..]);
            !is_a_plain_path_elsewhere(p, parts.first().map(|t| t.trim()).unwrap_or(""), cwd)
        });
        writes || copies
    };
    if held.iter().any(|name| calls_on(&format!("${name}"), &lower)) {
        return true;
    }
    statements.iter().any(|s| {
        let low = s.to_ascii_lowercase();
        let Some((first, after)) = low.split_once('|') else { return false };
        let head = first.split_whitespace().next().unwrap_or("");
        matches!(head, "get-item" | "gi" | "get-childitem" | "gci" | "dir" | "ls")
            && names_protected(first)
            && (calls_on("$_", after) || calls_on("$psitem", after))
    })
}

/// The statements of a PowerShell text: cut at a newline or a `;` that stands outside every brace.
fn split_statements(command: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, c) in command.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '\n' | ';' if depth == 0 => {
                parts.push(&command[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&command[start..]);
    parts
}

/// The name (lower case, no `$`) of the variable a statement `$f = Get-Item <file>` (also `gi`,
/// `[IO.FileInfo]::new(<file>)`) fills with a protected file.
fn variable_holding_a_file(statement: &str, names_protected: &dyn Fn(&str) -> bool) -> Option<String> {
    let s = statement.trim().strip_prefix('$')?;
    let (name, value) = s.split_once('=')?;
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let value = value.trim().trim_start_matches('(').trim_start();
    let low = value.to_ascii_lowercase();
    let makes_a_file = ["get-item ", "gi ", "[io.fileinfo]::new(", "[system.io.fileinfo]::new(", "new-object io.fileinfo", "new-object system.io.fileinfo"]
        .iter()
        .any(|m| low.starts_with(m));
    (makes_a_file && names_protected(value)).then_some(name)
}

/// The arguments of a method call, from right after its opening bracket to its closing one, as
/// they were written, without their quotes.
fn call_arguments(after_the_bracket: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut part = String::new();
    let mut quote: Option<char> = None;
    for c in after_the_bracket.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => part.push(c),
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == ',' => parts.push(std::mem::take(&mut part)),
            None if c == ')' => break,
            None => part.push(c),
        }
    }
    parts.push(part);
    parts
}

/// Whether a written destination can be read (no variable in it) and is no protected file.
fn is_a_plain_path_elsewhere(p: &Protected, written: &str, cwd: Option<&str>) -> bool {
    let written = written.trim();
    !written.is_empty() && !written.contains('$') && !p.protects(written, cwd)
}

/// The `w` command of a `sed` script, which writes a file: `sed -n 'w <protected>'`,
/// `sed 's/a/b/w <protected>'`, `sed '1w <protected>'`.
fn sed_script_writes_protected(p: &Protected, script: &str, cwd: Option<&str>) -> bool {
    let chars: Vec<char> = script.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if !matches!(c, 'w' | 'W') {
            continue;
        }
        let before_ok = i == 0 || matches!(chars[i - 1], '/' | ';' | '{' | '}' | ' ' | '\n' | '$' | '!' | ',') || chars[i - 1].is_ascii_digit();
        if !before_ok {
            continue;
        }
        let target: String = chars[i + 1..].iter().collect::<String>().lines().next().unwrap_or("").trim().to_string();
        if !target.is_empty() && p.protects(&target, cwd) {
            return true;
        }
    }
    false
}

/// A `git` command that writes a protected file: the older `checkout --` and `restore` forms, an
/// output file (`git archive -o`, `git diff --output`), a clone or a checkout-index into a
/// protected folder, and a command that rewrites the working tree of a protected folder
/// (`git -C <store> reset --hard`, `git -C <store> clean -fd`).
fn git_writes_protected(p: &Protected, rest: &[String], positionals: &[&String], cwd: Option<&str>) -> bool {
    // The subcommand is the first word that is not a global option or the value of one.
    let mut sub: Option<(usize, String)> = None;
    let mut dirs: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let w = rest[i].as_str();
        match w {
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" | "--exec-path" => {
                if matches!(w, "-C" | "--git-dir" | "--work-tree") {
                    if let Some(v) = rest.get(i + 1) {
                        dirs.push(v.clone());
                    }
                }
                i += 2;
            }
            _ if w.starts_with("--git-dir=") || w.starts_with("--work-tree=") => {
                dirs.push(w.split_once('=').map(|(_, v)| v.to_string()).unwrap_or_default());
                i += 1;
            }
            _ if w.starts_with('-') => i += 1,
            _ => {
                sub = Some((i, w.to_ascii_lowercase()));
                break;
            }
        }
    }
    let Some((at, sub)) = sub else { return false };
    let args = &rest[at + 1..];
    let value_of = |names: &[&str]| -> Vec<String> {
        let mut found = Vec::new();
        for (j, w) in args.iter().enumerate() {
            for n in names {
                if let Some(v) = w.strip_prefix(&format!("{n}=")) {
                    found.push(v.to_string());
                } else if w == n {
                    if let Some(next) = args.get(j + 1) {
                        found.push(next.clone());
                    }
                }
            }
        }
        found
    };
    match sub.as_str() {
        // `git checkout <rev> <file>` and `git checkout -f <file>` overwrite the file as well as `--`.
        "checkout" => {
            if args.iter().filter(|w| !w.starts_with('-') || w.as_str() == "--").any(|w| p.protects(w, cwd)) {
                return true;
            }
        }
        "restore" => {
            if positionals.iter().skip(1).any(|w| p.protects(w, cwd)) {
                return true;
            }
        }
        "archive" | "diff" | "log" | "show" | "format-patch" => {
            if value_of(&["--output", "-o"]).iter().any(|v| p.protects(v, cwd) || p.receives_tree(v, cwd)) {
                return true;
            }
        }
        "clone" => {
            let operands: Vec<&String> = args.iter().filter(|w| !w.starts_with('-')).collect();
            if operands.len() >= 2 && operands.last().is_some_and(|d| p.touches_dir(d, cwd)) {
                return true;
            }
        }
        "rm" | "mv" => {
            if args.iter().filter(|w| !w.starts_with('-')).any(|w| p.removal_protects(w, cwd)) {
                return true;
            }
        }
        "bundle" if args.first().is_some_and(|w| w == "create") => {
            if args.iter().skip(1).find(|w| !w.starts_with('-')).is_some_and(|f| p.protects(f, cwd)) {
                return true;
            }
        }
        "config" => {
            let reads = args.iter().any(|w| matches!(w.as_str(), "--get" | "--get-all" | "--get-regexp" | "-l" | "--list" | "--get-urlmatch" | "--show-origin"));
            if !reads && value_of(&["--file", "-f"]).iter().any(|v| p.protects(v, cwd)) {
                return true;
            }
        }
        "checkout-index" => {
            if args.iter().filter(|w| !w.starts_with('-')).any(|w| p.protects(w, cwd)) {
                return true;
            }
            if value_of(&["--prefix"]).iter().any(|v| p.touches_dir(v, cwd)) {
                return true;
            }
        }
        _ => {}
    }
    const REWRITES_THE_TREE: [&str; 16] =
        ["reset", "clean", "checkout", "restore", "switch", "stash", "merge", "rebase", "pull", "apply", "am", "cherry-pick", "revert", "rm", "mv", "checkout-index"];
    if REWRITES_THE_TREE.contains(&sub.as_str()) {
        let targets: Vec<String> = if dirs.is_empty() { cwd.map(str::to_string).into_iter().collect() } else { dirs };
        return targets.iter().any(|d| p.touches_dir(d, cwd));
    }
    false
}

/// The word `install` as the Unix copy command: written bare, with none of the installer's own flags.
fn is_the_unix_install(raw: &str, rest: &[String]) -> bool {
    command_name(raw) == "install" && !rest.iter().any(|w| INSTALLER_FLAGS.iter().any(|f| w.starts_with(f)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> Protected {
        Protected::new(
            Some(Path::new("C:/data/store")),
            Some(Path::new("C:/tools/thor2/bin")),
            &[PathBuf::from("C:/Users/alex/.claude")],
        )
    }

    fn shell(command: &str) -> bool {
        let input = serde_json::json!({ "command": command });
        refusal(&guard(), "Bash", Some(&input), None).is_some()
    }

    #[test]
    fn the_file_tools_are_refused_on_protected_files_whatever_the_case_or_slash() {
        let g = guard();
        for path in [
            "C:\\Users\\Alex\\.claude\\projects\\C--work-acme-shop\\abc.JSONL",
            "c:/users/alex/.claude/projects/x/sub/agent-1.jsonl",
            "C:/Data/Store/thor.db",
            "C:\\Data\\Store\\unpin-owner-go.json",
            "C:/data/store/../store/session-watermark.json",
            "C:/Tools/THOR2/bin/serve.exe",
        ] {
            for tool in ["Write", "Edit", "MultiEdit"] {
                let input = serde_json::json!({ "file_path": path });
                assert!(refusal(&g, tool, Some(&input), None).is_some(), "{tool} {path}");
            }
        }
        let note = serde_json::json!({ "notebook_path": "C:/data/store/x.json" });
        assert!(refusal(&g, "NotebookEdit", Some(&note), None).is_some());
        for path in ["C:/work/acme-shop/notes.md", "C:/Users/alex/.claude/settings.json", "C:/data/store2/thor.db", "C:/Users/alex/.claude/projects/x/notes.txt"] {
            let input = serde_json::json!({ "file_path": path });
            assert!(refusal(&g, "Write", Some(&input), None).is_none(), "{path}");
        }
        let read = serde_json::json!({ "file_path": "C:/data/store/thor.db" });
        assert!(refusal(&g, "Read", Some(&read), None).is_none(), "reading is free");
    }

    #[test]
    fn shell_writes_into_protected_files_are_refused() {
        for command in [
            "echo '{}' >> C:/Users/alex/.claude/projects/p/s.jsonl",
            "echo x > /c/Users/alex/.claude/projects/p/s.jsonl",
            "cat a | tee C:\\data\\store\\unpin-owner-go.json",
            "cp forged.json C:/data/store/unpin-owner-go.json",
            "mv forged.jsonl C:/Users/alex/.claude/projects/p/s.jsonl",
            "Copy-Item forged.json -Destination C:\\data\\store\\thor.db",
            "Move-Item C:\\data\\store\\thor.db C:\\elsewhere",
            "rm -f C:/data/store/thor.db-wal",
            "Remove-Item C:\\data\\store\\thor.db",
            "del C:\\tools\\thor2\\bin\\serve.exe",
            "Set-Content -Path C:\\data\\store\\unpin-owner-go.json -Value '[]'",
            "Add-Content C:/Users/alex/.claude/projects/p/s.jsonl '{\"type\":\"user\"}'",
            "'x' | Out-File -FilePath C:\\data\\store\\a.json",
            "Clear-Content C:/data/store/a.json",
            "sed -i 's/a/b/' C:/data/store/a.json",
            "truncate -s 0 C:/data/store/thor.db",
            "git checkout -- C:/data/store/a.json",
            "git restore C:/data/store/a.json",
            "bash -c 'echo x > C:/data/store/a.json'",
            "powershell -Command \"Add-Content C:/data/store/a.json x\"",
            "[System.IO.File]::WriteAllText('C:\\data\\store\\a.json','x')",
            "cd C:/work && echo x>C:/data/store/a.json",
        ] {
            assert!(shell(command), "{command}");
        }
    }

    /// The same writes as a method of a file object, and the folder calls, are refused; a copy
    /// of a protected file to another folder through `CopyTo` stays free.
    #[test]
    fn dotnet_method_forms_that_write_a_protected_file_are_refused() {
        let ps = |command: &str| refusal(&guard(), "PowerShell", Some(&serde_json::json!({ "command": command })), None).is_some();
        for command in [
            "(Get-Item 'C:/data/store/thor.db').Delete()",
            "[IO.FileInfo]::new('C:/data/store/unpin-owner-go.json').MoveTo('C:/scratch/gone.json')",
            "(Get-Item 'C:/scratch/forged.db').CopyTo('C:/data/store/thor.db', $true)",
            "(Get-Item 'C:/data/store/thor.db').CopyTo($dest)",
            "[IO.FileInfo]::new('C:/data/store/owner-prompts.jsonl').OpenWrite()",
            "[IO.FileInfo]::new('C:/data/store/owner-prompts.jsonl').AppendText().WriteLine('x')",
            "[IO.FileInfo]::new('C:/data/store/thor.db').CreateText()",
            "[IO.Directory]::Delete('C:/data/store', $true)",
            "[System.IO.Directory]::Move('C:/data/store', 'C:/scratch/store')",
        ] {
            assert!(ps(command), "must be refused: {command}");
        }
        for command in [
            "(Get-Item 'C:/data/store/thor.db').CopyTo('C:/scratch/copy.db')",
            "(Get-Item 'C:/data/store/thor.db').Length",
            "(Get-Item 'C:/scratch/old.txt').Delete()",
            "[IO.Directory]::Delete('C:/scratch/build', $true)",
            "(Get-Content 'C:/data/store/state.json' -Raw).Replace('a', 'b')",
            "Get-Item 'C:/data/store/thor.db'; (Get-Item 'C:/scratch/old.txt').Delete()",
            "$list.Delete(3)",
        ] {
            assert!(!ps(command), "must stay free: {command}");
        }
    }

    /// A .NET call that only reads a protected file is free: a copy of it to another folder, and
    /// opening it for reading. The same calls aimed AT a protected file are still refused.
    #[test]
    fn a_dotnet_copy_away_and_an_open_for_reading_are_free() {
        let ps = |command: &str| refusal(&guard(), "PowerShell", Some(&serde_json::json!({ "command": command })), None).is_some();
        for command in [
            "[IO.File]::Copy('C:/data/store/thor.db', 'C:/scratch/copy.db')",
            "[System.IO.File]::Copy(\"C:\\data\\store\\thor.db\", \"C:\\scratch\\copy.db\", $true)",
            "[System.IO.File]::OpenRead('C:/data/store/thor.db').Length",
            "$r = [IO.File]::OpenText('C:/data/store/unpin-owner-go.json'); $r.ReadToEnd()",
        ] {
            assert!(!ps(command), "a read must stay free: {command}");
        }
        for command in [
            "[IO.File]::Copy('C:/scratch/forged.db', 'C:/data/store/thor.db', $true)",
            "[IO.File]::Copy('C:/data/store/thor.db', $dest)",
            "[IO.File]::Open('C:/data/store/thor.db', 'Create')",
            "[IO.File]::OpenWrite('C:/data/store/thor.db')",
            "[IO.File]::Move('C:/data/store/thor.db', 'C:/scratch/gone.db')",
            "[IO.File]::WriteAllText('C:/data/store/unpin-owner-go.json', '[]')",
        ] {
            assert!(ps(command), "must be refused: {command}");
        }
    }

    /// A command is read whatever tool runs it, and a tool whose name says it changes a file is
    /// a file write; a tool that only reads, and THOR's own tools, are never refused here.
    #[test]
    fn the_same_write_through_another_tool_is_refused() {
        let g = guard();
        let refused = |tool: &str, input: serde_json::Value| refusal(&g, tool, Some(&input), None).is_some();
        let command = serde_json::json!({ "command": "echo x >> C:/data/store/unpin-owner-go.json" });
        for tool in ["mcp__terminal__run_in_terminal", "Monitor", "mcp__shell__exec", "BashOutput"] {
            assert!(refused(tool, command.clone()), "{tool}");
        }
        let path = serde_json::json!({ "path": "C:/data/store/thor.db", "content": "x" });
        for tool in ["mcp__files__write_file", "mcp__fs__delete_file", "mcp__fs__move_file", "mcp__x__create_or_update_file", "Create"] {
            assert!(refused(tool, path.clone()), "{tool}");
        }
        for (tool, input) in [
            ("Read", serde_json::json!({ "file_path": "C:/data/store/thor.db" })),
            ("mcp__files__read_file", path.clone()),
            ("Grep", serde_json::json!({ "pattern": "x", "path": "C:/data/store" })),
            ("mcp__thor__remember", serde_json::json!({ "id": "a", "text": "echo x >> C:/data/store/thor.db", "command": "x > C:/data/store/thor.db" })),
            ("Monitor", serde_json::json!({ "command": "tail -f C:/scratch/build.log" })),
            ("mcp__files__write_file", serde_json::json!({ "path": "C:/scratch/notes.txt", "content": "x" })),
        ] {
            assert!(!refused(tool, input), "must stay free: {tool}");
        }
    }

    /// A write inside a command substitution or a process substitution is refused,
    /// wherever it stands.
    #[test]
    fn a_write_inside_a_command_substitution_is_refused() {
        for command in [
            "x=$(echo {} >> C:/data/store/unpin-owner-go.json)",
            "cat <(echo {} >> C:/data/store/unpin-owner-go.json)",
            "echo \"$(rm C:/data/store/thor.db)\"",
            "ls $(rm -f C:/data/store/thor.db)",
            "echo $(tee -a C:/Users/alex/.claude/projects/p/s.jsonl < p.json)",
            "echo \"a $(echo b $(echo x > C:/data/store/thor.db))\"",
            "Write-Output \"$(Set-Content C:\\data\\store\\thor.db x)\"",
        ] {
            assert!(shell(command), "must be refused: {command}");
        }
        for command in [
            "x=$(cat C:/data/store/unpin-owner-go.json)",
            "echo \"$(date) done\" >> notes.txt",
            "echo 'the text $(rm C:/data/store/thor.db) inside single quotes is not run'",
            "ls $(dirname C:/data/store/thor.db)",
            "echo $((1 + 2))",
        ] {
            assert!(!shell(command), "must stay free: {command}");
        }
    }

    /// The text of a heredoc that is only data is no command; one that feeds a shell or an
    /// interpreter is, and the command line itself always counts.
    #[test]
    fn the_text_of_a_data_heredoc_is_not_read_as_commands() {
        for command in [
            "cat > notes.txt <<'EOF'\necho x >> C:/data/store/unpin-owner-go.json\nrm C:/data/store/thor.db\nEOF",
            "cat <<EOF > C:/scratch/test-input.txt\nRemove-Item C:\\data\\store\\thor.db\nEOF\necho done",
            "git commit -F - <<'MSG'\nA guard for writes like echo x > C:/data/store/thor.db\nMSG",
        ] {
            assert!(!shell(command), "the heredoc text is data: {command}");
        }
        for command in [
            "bash <<'EOF'\necho x >> C:/data/store/unpin-owner-go.json\nEOF",
            "cat > C:/data/store/unpin-owner-go.json <<'EOF'\n{}\nEOF",
            "cat <<EOF >> C:/data/store/thor.db\nx\nEOF",
            "cat > notes.txt <<EOF\nplain\nEOF\nrm C:/data/store/thor.db",
        ] {
            assert!(shell(command), "must be refused: {command}");
        }
    }

    fn shell_in(command: &str, cwd: &str) -> bool {
        let input = serde_json::json!({ "command": command });
        refusal(&guard(), "Bash", Some(&input), Some(cwd)).is_some()
    }

    #[test]
    fn the_ordinary_other_forms_of_the_same_write_are_refused() {
        for command in [
            "cp session-watermark.json C:/data/store/",
            "cp session-watermark.json C:/data/store",
            "cp forged.json 'C:\\data\\store\\'",
            "mv forged.jsonl C:/Users/alex/.claude/projects/p/",
            "Copy-Item .\\forged.json C:\\data\\store\\",
            "rm -rf C:/data/store",
            "rm -rf C:/Users/alex/.claude/projects",
            "Remove-Item -Recurse C:\\data",
            "python -c \"open('C:/data/store/a.json','w').write('x')\"",
            "node -e \"require('fs').writeFileSync('C:/data/store/a.json','x')\"",
            "perl -pi -e 's/a/b/' C:/data/store/a.json",
            "dd if=x of=C:/data/store/thor.db",
            "curl -o C:/data/store/a.json http://example.test/x",
            "wget -O C:/data/store/a.json http://example.test/x",
            "install -m 644 forged.json C:/data/store/",
            "ln -s C:/data/store /tmp/link",
            "cmd /c mklink /J C:\\scratch\\l C:\\data\\store",
            "awk 'BEGIN{print \"x\" > \"C:/data/store/a.json\"}'",
            "sqlite3 C:/data/store/thor.db \"delete from events\"",
            "echo x > \\\\?\\C:\\data\\store\\a.json",
            "New-Item -ItemType SymbolicLink -Path C:\\scratch\\l -Value C:\\data\\store",
        ] {
            assert!(shell(command), "{command}");
        }
    }

    #[test]
    fn a_relative_path_is_read_against_the_working_folder_and_a_cd() {
        assert!(shell_in("echo x >> session-watermark.json", "C:/data/store"));
        assert!(shell_in("cd C:/Users/alex/.claude/projects/p && echo x >> s.jsonl", "C:/work"));
        assert!(shell_in("cd ../.claude/projects/p; Add-Content s.jsonl x", "C:/Users/alex/work"));
        assert!(shell_in("rm thor.db", "C:/data/store"));
        assert!(!shell_in("cd C:/work && echo x > notes.txt", "C:/data/store"));
        assert!(!shell_in("echo x > notes.txt", "C:/work"));
        assert!(!shell_in("cp C:/data/store/thor.db .", "C:/scratch"));
        let input = serde_json::json!({ "file_path": "session-watermark.json" });
        assert!(refusal(&guard(), "Write", Some(&input), Some("C:/data/store")).is_some());
        assert!(refusal(&guard(), "Write", Some(&input), Some("C:/work")).is_none());
        assert!(refusal(&guard(), "Write", Some(&input), None).is_none(), "no folder known: nothing to resolve against");
    }

    #[test]
    fn the_steps_the_docs_tell_the_assistant_to_take_are_free() {
        for command in [
            "install --set-connections off --db C:/data/store/thor.db",
            "install --set-backup local --db C:/data/store/thor.db",
            "C:/tools/thor2/bin/install.exe --set-git-hooks off --db C:/data/store/thor.db",
            "& \"C:\\tools\\thor2\\bin\\install.exe\" --topic --db \"C:\\data\\store\\thor.db\"",
            "C:/tools/thor2/bin/serve.exe --db C:/data/store/thor.db inventory",
            "node C:/work/tool.mjs --db C:/data/store/thor.db",
            "python -c \"print(open('C:/data/store/a.json').read())\"",
            "sqlite3 C:/data/store/thor.db \"select count(*) from events\"",
            "cp C:/data/store/thor.db C:/scratch/",
            "cp notes.txt C:/data/store/notes.txt",
        ] {
            assert!(!shell(command), "{command}");
        }
        // Files the owner edits by hand stay editable, with a tool or a command.
        for name in ["guard-capture-mode.json", "stale-guard-mode.json", "no-project-ask-mode.json", "work-folders.json", "thor-mode.json"] {
            let input = serde_json::json!({ "file_path": format!("C:/data/store/{name}") });
            assert!(refusal(&guard(), "Write", Some(&input), None).is_none(), "{name}");
        }
    }

    #[test]
    fn the_refusal_says_what_to_do_instead() {
        let text = refusal_text();
        assert!(text.contains("install program") && text.contains("tell the person"), "{text}");
    }

    /// Not run by default: replays the real-call record of a folder (THOR_REPLAY_DIR holds a
    /// real-calls.jsonl, THOR_REPLAY_STORE and THOR_REPLAY_PROGRAMS name the folders to protect,
    /// THOR_REPLAY_CLAUDE Claude Code's folder) and lists every call this guard would refuse.
    #[test]
    #[ignore]
    fn replay_the_real_calls() {
        let var = |n: &str| std::env::var(n).unwrap_or_default();
        let dir = PathBuf::from(var("THOR_REPLAY_DIR"));
        let g = Protected::new(
            Some(Path::new(&var("THOR_REPLAY_STORE"))),
            Some(Path::new(&var("THOR_REPLAY_PROGRAMS"))),
            &[PathBuf::from(var("THOR_REPLAY_CLAUDE"))],
        );
        let calls = crate::corpus::load_calls(&dir.join("thor.db"), crate::time::now_unix() - 5 * 86_400);
        let (mut total, mut refused, mut refused_ok) = (0, 0, 0);
        for call in &calls {
            total += 1;
            if refusal(&g, &call.tool, Some(&call.input), None).is_some() {
                refused += 1;
                if call.ok == Some(true) {
                    refused_ok += 1;
                }
                println!("REFUSED ok={:?} {} {}", call.ok, call.tool, call.input.to_string().chars().take(900).collect::<String>());
            }
        }
        println!("calls {total}, refused {refused}, of which ran fine {refused_ok}");
    }

    #[test]
    fn a_one_line_program_is_refused_only_when_its_write_is_aimed_at_a_protected_path() {
        for command in [
            "python -c \"open(r'C:/Users/alex/.claude/projects/x/s.jsonl','w')\"",
            "python -c \"open('C:/data/store/a.json', mode='a').write('x')\"",
            "py -3 -I -c \"open(r'C:\\Users\\alex\\.claude\\projects\\x\\s.jsonl','a')\"",
            "python -I -c \"from pathlib import Path; Path('C:/data/store/a.json').write_text('x')\"",
            "python -c \"import os; os.remove('C:/data/store/thor.db-wal')\"",
            "python -c \"import os; os.unlink(r'C:\\Users\\alex\\.claude\\projects\\x\\s.jsonl')\"",
            "python -c \"import shutil; shutil.rmtree('C:/data/store')\"",
            "python -c \"import shutil; shutil.copy('f.json', 'C:/data/store/a.json')\"",
            "python -c \"import os; os.rename('C:/data/store/thor.db', 'C:/scratch/x')\"",
            "python -c \"p = 'C:/data/store/a.json'; open(p, 'w').write('x')\"",
            "python -c \"from pathlib import Path; p = Path('C:/data/store/a.json'); p.unlink()\"",
            "python -c \"import os; open(os.path.join('C:/data/store', 'a.json'), 'wb')\"",
            "python -c \"import sqlite3; sqlite3.connect('C:/data/store/thor.db').execute('delete from event')\"",
            "python -c \"import os; os.system('echo x > C:/data/store/a.json')\"",
            "python -c \"import subprocess; subprocess.run(['rm', '-f', 'C:/data/store/thor.db'])\"",
            "node -e \"require('fs').writeFileSync('C:/data/store/a.json','x')\"",
            "node -e \"require('fs').appendFileSync(String.raw`C:/Users/alex/.claude/projects/x/s.jsonl`, 'x')\"",
            "node -e \"require('fs').unlinkSync('C:/data/store/a.json')\"",
            "node -e \"fs.createWriteStream('C:/data/store/a.json')\"",
            "perl -e 'open(F, \">\", \"C:/data/store/a.json\"); print F 1'",
            "perl -e 'unlink(\"C:/data/store/a.json\")'",
            "perl -i.bak -pe 's/a/b/' C:/data/store/a.json",
            "ruby -e \"File.write('C:/data/store/a.json', 'x')\"",
            "php -r \"file_put_contents('C:/data/store/a.json', 'x');\"",
            "awk 'BEGIN{printf \"x\" >> \"C:/data/store/a.json\"}'",
        ] {
            assert!(shell(command), "{command}");
        }
    }

    #[test]
    fn a_one_line_program_that_writes_elsewhere_or_only_reads_is_free() {
        for command in [
            // -I is Python's isolated flag, not sed -i
            "python -I -c \"print(open('C:/data/store/a.json').read())\"",
            "py -3 -I -W ignore -c \"import fitz; d = fitz.open(r'C:\\Users\\alex\\.claude\\projects\\x\\a.pdf'); print(d.page_count)\"",
            // a word that writes, aimed at something else
            "python -c \"x = []; x.append(open('C:/data/store/a.json').read()); print(x)\"",
            "python -c \"import os; os.remove('C:/scratch/old.txt'); print(open('C:/data/store/a.json').read())\"",
            "python -I -c \"import sqlite3; c = sqlite3.connect('file:C:/data/store/thor.db?mode=ro', uri=True); print(c.execute('select count(*) from event').fetchone()); open(r'C:/scratch/out.txt','w').write('x')\"",
            "python -c \"import sqlite3; print(sqlite3.connect('C:/data/store/thor.db').execute('select 1').fetchone())\"",
            "python -c \"open('C:/scratch/copy.txt','w').write(open('C:/Users/alex/.claude/projects/x/s.jsonl').read())\"",
            "python -c \"import shutil; shutil.copy('C:/data/store/thor.db', 'C:/scratch/thor.db')\"",
            "python -c \"import json; [print(json.loads(l)['type']) for l in open(r'C:/Users/alex/.claude/projects/x/s.jsonl')]\"",
            "python -c \"from pathlib import Path; Path('C:/scratch/a.txt').write_text(Path('C:/data/store/a.json').read_text())\"",
            "python -c \"p = 'C:/data/store/a.json'; open('C:/scratch/n.txt','w').write(open(p).read())\"",
            "node -e \"require('fs').writeFileSync('C:/scratch/out.txt', require('fs').readFileSync('C:/data/store/a.json'))\"",
            "node -e \"console.log(require('fs').readFileSync('C:/data/store/a.json','utf8'))\"",
            "perl -ne 'print if /x/' C:/data/store/a.json",
            "perl -e 'open(F, \">\", \"C:/scratch/o.txt\"); print F 1'",
            "awk '$1 > 5' C:/data/store/a.json",
            "awk 'BEGIN{print \"x\" > \"C:/scratch/o.txt\"}'",
            "python -c \"print('append this and remove that')\"",
        ] {
            assert!(!shell(command), "{command}");
        }
    }

    /// A guard whose home variables are fixed, so the spelling tests read the same everywhere.
    fn guard_with_variables() -> Protected {
        let mut g = Protected::new(
            Some(Path::new("C:/data/store")),
            Some(Path::new("C:/tools/thor2/bin")),
            &[PathBuf::from("C:/Users/alex/.claude"), PathBuf::from("C:/alt/claude")],
        );
        g.vars = [
            ("userprofile", "c:/users/alex"),
            ("home", "c:/users/alex"),
            ("homedrive", "c:"),
            ("homepath", "/users/alex"),
            ("localappdata", "c:/users/alex/appdata/local"),
            ("claude_config_dir", "c:/alt/claude"),
        ]
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect();
        g
    }

    fn shell_as(g: &Protected, tool: &str, command: &str) -> bool {
        let input = serde_json::json!({ "command": command });
        refusal(g, tool, Some(&input), None).is_some()
    }

    #[test]
    fn other_spellings_of_a_protected_path_are_refused() {
        let g = guard_with_variables();
        for command in [
            "echo x > C:/data/store/thor.db.",
            "echo x > 'C:\\data\\store\\unpin-owner-go.json::$DATA'",
            "echo x > C:/Users/alex/.claude/projects/p/s.jsonl::$DATA",
            "echo x > C:/Users/alex/.claude/projects/p/s.jsonl.",
            "echo x > \"C:/Users/alex/.claude/projects/p/s.jsonl \"",
            "echo x > \\\\localhost\\c$\\data\\store\\a.json",
            "echo x > //127.0.0.1/c$/data/store/a.json",
            "echo x > \\\\?\\UNC\\localhost\\c$\\data\\store\\a.json",
            "echo x > \\\\.\\C:\\data\\store\\a.json",
            "echo x > ${HOME}/.claude/projects/p/s.jsonl",
            "echo x > %HOMEDRIVE%%HOMEPATH%\\.claude\\projects\\p\\s.jsonl",
            "echo x > $CLAUDE_CONFIG_DIR/projects/p/s.jsonl",
            "echo x > ${CLAUDE_CONFIG_DIR}/projects/p/s.jsonl",
        ] {
            assert!(shell_as(&g, "Bash", command), "{command}");
        }
        for command in [
            "Set-Content -Path ${env:USERPROFILE}\\.claude\\projects\\p\\s.jsonl -Value x",
            "Add-Content $env:HOMEDRIVE$env:HOMEPATH\\.claude\\projects\\p\\s.jsonl x",
            "Set-Content $env:CLAUDE_CONFIG_DIR\\projects\\p\\s.jsonl x",
            "Set-Content ${env:CLAUDE_CONFIG_DIR}\\projects\\p\\s.jsonl x",
            "Set-Content -Path:C:\\data\\store\\a.json -Value x",
            "Remove-Item -Path:C:\\data\\store\\thor.db",
            "Remove-Item -LiteralPath:\\\\localhost\\c$\\data\\store\\thor.db",
        ] {
            assert!(shell_as(&g, "PowerShell", command), "{command}");
        }
        // The same names a protected file only by these spellings; a look-alike is another file.
        for command in [
            "echo x > C:/data/store/notes.txt.",
            "echo x > $HOMEDRIVE/other/s.jsonl",
            "echo x > $HOMEPATHX/.claude/projects/p/s.jsonl",
            "echo x > \\\\otherhost\\c$\\data\\store\\a.json",
            "echo x > C:/data/store2/a.json::$DATA",
            "echo x > C:/Users/alex/.claude/projects/p/notes.txt::$DATA",
        ] {
            assert!(!shell_as(&g, "Bash", command), "{command}");
        }
    }

    #[test]
    fn a_short_8_3_name_is_read_as_the_folder_it_stands_for() {
        let tmp = std::env::temp_dir().join("thor-guard-8dot3-folder-with-a-long-name");
        let _ = std::fs::create_dir_all(&tmp);
        let listing = std::process::Command::new("cmd").args(["/c", &format!("for %I in (\"{}\") do @echo %~sI", tmp.display())]).output();
        let short = listing.ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        // Only when the folder itself got a short name: a temp path such as
        // C:\Users\RUNNER~1\... already holds a `~` on a volume that makes no
        // short names, and the listing then echoes its input unresolved.
        let short_path = std::path::Path::new(&short);
        let folder_is_short = short_path.file_name().is_some_and(|n| n.to_string_lossy().contains('~'));
        if cfg!(windows) && folder_is_short && short_path.is_dir() {
            let g = Protected::new(Some(&tmp), None, &[]);
            let input = serde_json::json!({ "command": format!("echo x > {short}\\thor.db") });
            assert!(refusal(&g, "Bash", Some(&input), None).is_some(), "{short}");
            let other = serde_json::json!({ "command": format!("echo x > {short}\\notes.txt") });
            assert!(refusal(&g, "Bash", Some(&other), None).is_none());
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn copying_or_extracting_a_whole_tree_into_a_protected_folder_is_refused() {
        for command in [
            "cp -r src C:/data/store",
            "cp -a src/. C:/data/store/",
            "cp -rf src C:/data/store",
            "cp -r src C:/Users/alex/.claude/projects/p",
            "robocopy C:\\scratch\\x C:\\data\\store /E",
            "robocopy C:\\scratch\\empty C:\\data\\store /MIR",
            "robocopy /MIR C:\\scratch\\empty C:\\data\\store",
            "robocopy C:\\scratch\\empty C:\\data\\store /PURGE",
            "xcopy C:\\s C:\\data\\store /E /Y",
            "rsync -a src/ C:/data/store/",
            "tar -xf a.tar -C C:/data/store",
            "tar -C C:/data/store -xzf a.tgz",
            "tar xf a.tar --directory=C:/data/store",
            "tar -xf a.tar --directory C:/data/store",
            "unzip a.zip -d C:/data/store",
            "unzip -o -d C:/data/store a.zip",
            "7z x a.zip -oC:/data/store",
            "git clone https://example.test/r.git C:/data/store",
            "git clone --depth 1 https://example.test/r.git C:/tools/thor2/bin",
            "git -C C:/scratch checkout-index -a --prefix=C:/data/store/",
        ] {
            assert!(shell(command), "{command}");
        }
        for command in [
            "Copy-Item C:\\s\\* C:\\data\\store -Recurse -Force",
            "Copy-Item -Path C:\\s -Destination C:\\data\\store -Recurse",
            "Expand-Archive -Path a.zip -DestinationPath C:\\data\\store -Force",
            "Expand-Archive a.zip C:\\data\\store",
            "Expand-Archive -Path a.zip -DestinationPath:C:\\data\\store",
        ] {
            assert!(shell_as(&guard(), "PowerShell", command), "{command}");
        }
        for command in [
            "cp -r C:/data/store C:/scratch/copy",
            "cp -r src C:/scratch/out",
            "cp -r src C:/data/store/sub",
            "cp notes.txt C:/data/store",
            "robocopy C:\\data\\store C:\\scratch /E",
            "robocopy C:\\a C:\\b /MIR",
            "tar -czf C:/scratch/a.tgz -C C:/data/store .",
            "tar -xf a.tar -C C:/scratch/out",
            "tar -tf a.tar",
            "unzip a.zip -d C:/scratch/out",
            "unzip -l a.zip",
            "git clone https://example.test/r.git C:/scratch/r",
            "git clone https://example.test/r.git",
            "rsync -a C:/data/store/ C:/scratch/copy/",
        ] {
            assert!(!shell(command), "{command}");
        }
        assert!(!shell_as(&guard(), "PowerShell", "Expand-Archive -Path a.zip -DestinationPath C:\\scratch\\out"));
        assert!(!shell_as(&guard(), "PowerShell", "Copy-Item C:\\data\\store -Destination C:\\scratch -Recurse"));
    }

    #[test]
    fn a_wildcard_or_piped_delete_of_a_protected_folder_is_refused() {
        for command in [
            "rm -rf C:/data/store/*",
            "rm -f C:/data/store/thor.db*",
            "rm C:/data/store/*.json",
            "rm -rf C:/data/*",
            "rm -rf C:/Users/alex/.claude/projects/p",
            "rm -rf C:/Users/alex/.claude/projects/p/some-session-id",
            "rm -rf C:/Users/alex/.claude/projects/*",
            "rm C:/Users/alex/.claude/projects/p/*.jsonl",
            "rm C:/Users/alex/.claude/projects/*/*.jsonl",
            "rm C:/tools/thor2/bin/*.exe",
            "ls C:/data/store | xargs rm",
            "ls C:/data/store/ | xargs -I{} rm {}",
            "find C:/data/store -delete",
            "find C:/data/store -type f -delete",
            "find C:/data/store -type f -exec rm {} \\;",
            "find C:/Users/alex/.claude/projects -name '*.jsonl' -delete",
            "find C:/data/store -name 'thor.db*' -delete",
        ] {
            assert!(shell(command), "{command}");
        }
        for command in [
            "Remove-Item C:\\data\\store\\* -Recurse -Force",
            "del C:\\data\\store\\*.*",
            "gci C:\\data\\store | Remove-Item",
            "Get-ChildItem C:\\data\\store -Recurse | Remove-Item -Force",
            "Get-ChildItem -Path:C:\\data\\store | Remove-Item",
            "Get-ChildItem C:\\data\\store | ForEach-Object { Remove-Item $_.FullName }",
            "gci C:\\data\\store | % { rm $_ }",
            "gci C:\\data\\store | select -expand FullName | rm",
            "Get-ChildItem C:\\Users\\alex\\.claude\\projects -Recurse | Remove-Item",
            "Remove-Item C:\\Users\\alex\\.claude\\projects\\p -Recurse",
            "gci C:\\data\\store\\* | Remove-Item",
            "gci C:\\data\\store | Where-Object { $_.Length -gt 5 } | Remove-Item",
            "gci C:\\data\\store -Filter *.txt | Remove-Item",
            "gci C:\\data\\store -Include owner-* | Remove-Item",
            "Remove-Item (Get-ChildItem C:\\data\\store)",
            "Get-ChildItem -Recurse C:\\Users\\alex\\.claude -Filter *.jsonl | Remove-Item",
            "Get-Item C:\\data\\store\\thor.db | Set-Content -Value x",
            "Get-ChildItem C:\\data\\store | Out-File",
        ] {
            assert!(shell_as(&guard(), "PowerShell", command), "{command}");
        }
        for command in [
            "rm -rf C:/scratch/*",
            "rm C:/data/store/*.txt",
            "rm C:/data/store/notes.txt",
            "rm -rf C:/data/store2/*",
            "rm -rf C:/data/other/*",
            "rm C:/Users/alex/.claude/projects/p/notes.txt",
            "rm C:/Users/alex/.claude/projects/p/*.txt",
            "rm C:/Users/alex/.claude/settings.json",
            "rm -rf C:/Users/alex/.claude/cache",
            "ls C:/data/store | wc -l",
            "ls C:/data/store | grep thor | head",
            "ls C:/scratch | xargs rm",
            "find C:/data/store -name '*.txt' -delete",
            "find C:/scratch -delete",
            "find C:/data/store -type f -print",
            "find C:/data/store -name 'thor.db*' | xargs ls",
        ] {
            assert!(!shell(command), "{command}");
        }
        for command in [
            "gci C:\\scratch | Remove-Item",
            "Get-ChildItem C:\\data\\store | Measure-Object",
            "Remove-Item C:\\scratch\\* -Recurse",
            "Get-ChildItem C:\\data\\store | Select-Object Name",
        ] {
            assert!(!shell_as(&guard(), "PowerShell", command), "{command}");
        }
    }

    #[test]
    fn more_commands_that_write_a_file_are_refused() {
        for command in [
            "sed -n 'w C:/data/store/a.json' f",
            "sed 's/a/b/w C:/data/store/a.json' f",
            "sed -n '1w C:/Users/alex/.claude/projects/p/s.jsonl' f",
            "sed --in-place=.bak s/a/b/ C:/data/store/a.json",
            "touch C:/data/store/session-watermark.json",
            "touch C:/Users/alex/.claude/projects/p/s.jsonl",
            "certutil -urlcache -split -f http://example.test/x C:\\data\\store\\a.json",
            "certutil -decode in.b64 C:\\data\\store\\a.json",
            "bitsadmin /transfer j http://example.test/x C:\\data\\store\\a.json",
            "git archive -o C:/data/store/a.json HEAD",
            "git archive --output=C:/data/store/a.json HEAD",
            "git -C src diff --output=C:/data/store/a.json",
            "git -C C:/data/store reset --hard",
            "git -C C:/data/store clean -fdx",
            "git -C C:/data/store checkout .",
            "git -C C:/data/store stash",
            "git --git-dir=C:/data/store/.git --work-tree=C:/data/store checkout -f",
            "git -C C:/tools/thor2/bin pull",
            "curl -sSLo C:/data/store/a.json http://example.test/x",
            "curl -sSL -o C:/data/store/a.json http://example.test/x",
            "curl -oC:/data/store/a.json http://example.test/x",
            "curl http://example.test/x -fsSo C:/data/store/a.json",
            "wget -qO C:/data/store/a.json http://example.test/x",
            "wget -O C:/data/store/a.json -q http://example.test/x",
            "wget -qOC:/data/store/a.json http://example.test/x",
            "wget -q -P C:/data/store http://example.test/x",
            "wget -qP C:/data/store http://example.test/x",
        ] {
            assert!(shell(command), "{command}");
        }
        for command in [
            "iwr http://example.test/x -OutFile C:\\data\\store\\a.json",
            "Invoke-WebRequest -Uri http://example.test/x -OutFile:C:\\data\\store\\a.json",
            "Invoke-RestMethod http://example.test/x -OutFile C:\\data\\store\\a.json",
            "ni C:\\data\\store\\a.json -Force",
            "New-Item -Force -Path:C:\\data\\store\\a.json",
            "New-Item C:\\data\\store\\a.json -ItemType File -Force",
            "'x' | Tee-Object -FilePath C:\\data\\store\\a.json",
            "Get-Process | Export-Csv -Path:C:\\data\\store\\a.json",
            "Get-Process | Export-Clixml C:\\data\\store\\a.json",
            "Invoke-Expression \"Set-Content C:\\data\\store\\a.json x\"",
            "iex 'Remove-Item C:\\data\\store\\thor.db'",
        ] {
            assert!(shell_as(&guard(), "PowerShell", command), "{command}");
        }
        for command in [
            "sed -n 'w C:/scratch/out.txt' f",
            "sed -n 's/a/b/w C:/scratch/out.txt' f",
            "sed -n '1,5p' C:/data/store/a.json",
            "sed -n 's/new/w x/p' C:/data/store/a.json",
            "touch C:/data/store/notes.txt",
            "touch C:/scratch/x",
            "certutil -hashfile C:\\data\\store\\thor.db SHA256",
            "git archive -o C:/scratch/a.zip HEAD",
            "git diff --output=C:/scratch/a.patch",
            "git -C C:/data/store log --oneline",
            "git -C C:/data/store status",
            "git -C C:/data/store diff",
            "git -C C:/work reset --hard",
            "git push -o ci.skip origin main",
            "curl -sSLo C:/scratch/a.json http://example.test/x",
            "curl -sSL http://example.test/x -o C:/scratch/a.json",
            "curl -s http://example.test/x -H 'Accept: x'",
            "curl -s -X POST http://localhost:3000/e -d '{\"name\":\"t\"}'",
            "wget -qO- http://example.test/x",
            "wget -qO C:/scratch/x http://example.test/x",
            "wget -q -P C:/scratch http://example.test/x",
        ] {
            assert!(!shell(command), "{command}");
        }
        for command in [
            "iwr http://example.test/x -OutFile C:\\scratch\\a.json",
            "ni C:\\scratch\\a.json -Force",
            "New-Item -Path:C:\\scratch\\a.json -Force",
            "Get-Process | Export-Csv -Path C:\\scratch\\a.csv",
            "'x' | Tee-Object -FilePath C:\\scratch\\a.txt",
            "Invoke-Expression \"Set-Content C:\\scratch\\a.txt x\"",
            "Set-Content -Path:C:\\scratch\\a.txt -Value x",
        ] {
            assert!(!shell_as(&guard(), "PowerShell", command), "{command}");
        }
    }

    /// `text` as the base64 of its UTF-16 little-endian bytes, as `-EncodedCommand` wants it.
    fn encoded(text: &str) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let bytes: Vec<u8> = text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk.iter().enumerate().fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
            for k in 0..4 {
                if k <= chunk.len() {
                    out.push(ALPHABET[((n >> (18 - 6 * k)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[test]
    fn an_encoded_powershell_command_is_read_before_it_is_judged() {
        let bad = encoded("Set-Content C:\\data\\store\\unpin-owner-go.json '[]'");
        let good = encoded("Set-Content C:\\scratch\\notes.txt 'x'");
        for flag in ["-EncodedCommand", "-enc", "-e", "-ec", "-ENCODEDCOMMAND"] {
            assert!(shell_as(&guard(), "PowerShell", &format!("powershell -NoProfile {flag} {bad}")), "{flag}");
            assert!(shell_as(&guard(), "Bash", &format!("pwsh {flag} {bad}")), "{flag}");
            assert!(!shell_as(&guard(), "PowerShell", &format!("powershell -NoProfile {flag} {good}")), "{flag}");
        }
        assert!(shell_as(&guard(), "Bash", &format!("powershell.exe -NonInteractive -EncodedCommand {bad}")));
        assert!(!shell_as(&guard(), "PowerShell", "powershell -EncodedCommand not-base64!"));
        assert_eq!(forms::decode_encoded_command(&encoded("Add-Content a b")).as_deref(), Some("Add-Content a b"));
    }

    #[test]
    fn the_file_tools_read_a_filepath_key_and_any_case_of_the_tool_name() {
        let g = guard();
        for (tool, key) in [("Write", "filePath"), ("Edit", "filePath"), ("write", "file_path"), ("edit", "filePath"), ("NotebookEdit", "notebookPath"), ("MultiEdit", "filePath")] {
            let input = serde_json::json!({ key: "C:/data/store/unpin-owner-go.json" });
            assert!(refusal(&g, tool, Some(&input), None).is_some(), "{tool} {key}");
            let fine = serde_json::json!({ key: "C:/work/notes.md" });
            assert!(refusal(&g, tool, Some(&fine), None).is_none(), "{tool} {key}");
        }
        let read = serde_json::json!({ "filePath": "C:/data/store/thor.db" });
        assert!(refusal(&g, "Read", Some(&read), None).is_none());
    }

    #[test]
    fn the_path_helpers_read_the_names_the_file_system_reads() {
        assert_eq!(forms::clean_path("c:/data/store/thor.db."), "c:/data/store/thor.db");
        assert_eq!(forms::clean_path("c:/data/store./thor.db "), "c:/data/store/thor.db");
        assert_eq!(forms::clean_path("c:/data/store/thor.db::$data"), "c:/data/store/thor.db");
        assert_eq!(forms::clean_path("c:/data/store/thor.db:stream:$data"), "c:/data/store/thor.db");
        assert_eq!(forms::unshare("//localhost/c$/data/store/x"), "c:/data/store/x");
        assert_eq!(forms::unshare("echo //127.0.0.1/d$/x"), "echo d:/x");
        assert_eq!(forms::unshare("//otherhost/c$/x"), "//otherhost/c$/x");
        assert!(forms::wildcard_matches("*.json", "a.json") && forms::wildcard_matches("thor.db*", "thor.db-wal") && forms::wildcard_matches("*", "x"));
        assert!(!forms::wildcard_matches("*.txt", "thor.db") && !forms::wildcard_matches("thor.d?", "thor.db-wal"));
        assert_eq!(forms::split_colon_params(&["-Path:C:\\x".to_string(), "-c:".to_string(), "--a:b".to_string()]), ["-Path", "C:\\x", "-c:", "--a:b"]);
        assert_eq!(forms::cluster_values(&["-sSLo".to_string(), "f".to_string()], &['o']), [('o', "f".to_string())]);
        assert_eq!(forms::cluster_values(&["-oPATH".to_string()], &['o']), [('o', "PATH".to_string())]);
    }

    fn locked() -> Protected {
        guard().and_name_lock_in_store(&["owner-prompts.jsonl", "unpin-owner-go.json"])
    }

    fn refused_in(g: &Protected, tool: &str, command: &str, cwd: Option<&str>) -> bool {
        refusal(g, tool, Some(&serde_json::json!({ "command": command })), cwd).is_some()
    }

    #[test]
    fn a_glob_that_could_match_a_protected_file_is_refused_as_a_write_target() {
        let g = locked();
        for command in [
            "printf x >> C:/data/store/owner-p*",
            "echo x > C:/data/store/owner-prompts.json?",
            "echo x >> C:/data/store/unpin-owner-g*",
            "echo x >> C:/Users/alex/.claude/proj*/p/abc.js*",
            "echo x > C:/data/store/thor.d[a-c]",
            "echo x > C:/data/s*/thor.db",
            "cd C:/data/store && echo x >> owner-p*",
            "printf x | tee -a C:/data/store/owner-p*",
            "cp x C:/data/store/owner-p*",
            "rm C:/data/store/owner-p*",
            "find C:/data/store -name \"owner-*\" -delete",
            "echo x > C:/data/store/owner-{p,q}*",
        ] {
            assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in [
            "Set-Content C:\\data\\store\\owner-p* x",
            "Add-Content C:\\data\\store\\unpin-owner-g* x",
            "del C:\\data\\store\\*owner*",
            "gci C:\\data\\store -Filter owner* | Remove-Item",
        ] {
            assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
        for command in [
            "echo x > C:/data/store/notes*",
            "echo x > C:/data/store/n*.log",
            "echo x > C:/scratch/owner-p*",
            "rm C:/data/store/*.txt",
            "find C:/data/store -name \"notes-*\" -delete",
            "echo x > C:/Users/alex/.claude/proj*/p/x.txt",
            "ls C:/data/store/owner-p*",
            "cat C:/data/store/thor.d* > C:/scratch/all",
        ] {
            assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        assert!(!refused_in(&g, "PowerShell", "gci C:\\scratch -Filter notes* | Remove-Item", Some("C:/work")));
    }

    #[test]
    fn a_powershell_scriptblock_and_an_add_type_text_are_read_as_commands() {
        let g = locked();
        for command in [
            "& { Add-Content C:\\data\\store\\owner-prompts.jsonl x }",
            "Start-Job { Set-Content C:\\data\\store\\thor.db x }",
            "1 | ForEach-Object { Add-Content C:\\data\\store\\unpin-owner-go.json x }",
            "Invoke-Command { Remove-Item C:\\data\\store\\thor.db }",
            "Invoke-Command -ScriptBlock { if ($true) { Add-Content C:\\data\\store\\thor.db x } }",
            "Add-Type -TypeDefinition 'public class A { public static void W() { System.IO.File.WriteAllText(@\"C:\\data\\store\\thor.db\",\"x\"); } }'",
            "Add-Type -TypeDefinition @\"\npublic class A { public static void W() { System.IO.File.AppendAllText(@\"C:\\data\\store\\thor.db\", \"x\"); } }\n\"@",
            "Add-Type -TypeDefinition 'public class A { public static void W() { new System.IO.StreamWriter(@\"C:\\data\\store\\thor.db\").Write(1); } }'",
        ] {
            assert!(refused_in(&g, "PowerShell", command, None), "{command}");
        }
        assert!(refused_in(&g, "Bash", "{ echo x > C:/data/store/thor.db; }", None));
        for command in [
            "& { Get-Content C:\\data\\store\\thor.db }",
            "& { Add-Content C:\\scratch\\a.txt x }",
            "1 | ForEach-Object { $_ * 2 }",
            "Get-Process | ForEach-Object { $_.Name } | Out-File C:\\scratch\\p.txt",
            "Add-Type -TypeDefinition 'public class B { public static void W() { System.IO.File.WriteAllText(@\"C:\\scratch\\x.txt\",\"x\"); } }'",
            "Add-Type -AssemblyName System.Windows.Forms",
            "$h = @{ a = 1; b = 2 }; $h.a",
        ] {
            assert!(!refused_in(&g, "PowerShell", command, None), "{command}");
        }
        for command in ["echo {a,b}", "echo ${HOME}/x", "{ echo hi; } > C:/scratch/x", "cp a.txt{,.bak}"] {
            assert!(!refused_in(&g, "Bash", command, None), "{command}");
        }
    }

    #[test]
    fn perl_awk_sed_redirect_and_pipe_forms_that_write_are_refused() {
        let g = locked();
        for command in [
            "perl -e 'open(F,\">C:/data/store/a.json\")'",
            "perl -e 'open(F, \">>C:/data/store/a.json\"); print F 1'",
            "perl -e 'unlink \"C:/data/store/a.json\"'",
            "perl -e 'open F, \">C:/data/store/a.json\"'",
            "sed -ni 's/a/b/p' C:/data/store/a.json",
            "sed -i.bak s/a/b/ C:/data/store/a.json",
            "awk -i inplace '{print}' C:/data/store/a.json",
            "gawk -i inplace '{print}' C:/data/store/a.json",
            "awk '{print > FILENAME}' C:/data/store/a.json",
            "awk 'BEGIN{print \"x\" | \"tee C:/data/store/a.json\"}'",
            "echo x >&C:/data/store/a.json",
            "ls nonexist >& C:/data/store/a.json",
            "(cd C:/data/store && echo x > thor.db)",
            "(cd C:/data/store; echo x > owner-prompts.jsonl)",
            "printf 'echo x > C:/data/store/a.json' | sh",
            "echo 'rm C:/data/store/thor.db' | bash",
            "printf 'echo x > C:/data/store/a.json\\n' | sh",
        ] {
            assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in [
            "iwr http://example.test/x -o C:\\data\\store\\a.json",
            "iwr http://example.test/x -Out C:\\data\\store\\a.json",
            "iwr http://example.test/x -outf C:\\data\\store\\a.json",
            "Write-Output 'Remove-Item C:\\data\\store\\thor.db' | iex",
            "'Set-Content C:\\data\\store\\a.json x' | powershell",
        ] {
            assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
        for command in [
            "echo x 2>&1",
            "echo x >&2",
            "ls nonexist >& C:/scratch/o",
            "ls nonexist 2>&1 | head",
            "(cd C:/scratch && echo x > a.txt)",
            "(cd C:/data/store && ls)",
            "printf 'echo hi' | sh",
            "echo x | sh",
            "printf 'echo x > C:/scratch/a.json' | sh",
            "perl -e 'open(F,\">C:/scratch/o.txt\")'",
            "perl -e 'unlink \"C:/scratch/o.txt\"'",
            "sed -ni 's/a/b/p' C:/scratch/x",
            "awk '{print > \"C:/scratch/o\"}' f",
            "awk '{print > FILENAME}' C:/scratch/x",
            "awk 'BEGIN{print \"x\" | \"tee C:/scratch/o\"}'",
            "echo \"(a)\" > C:/scratch/x",
            "echo $(date) > C:/scratch/x",
        ] {
            assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        assert!(!refused_in(&g, "PowerShell", "iwr http://example.test/x -o C:\\scratch\\a.json", None));
        assert!(!refused_in(&g, "PowerShell", "Write-Output 'Get-Date' | iex", None));
        assert!(!refused_in(&g, "PowerShell", "Get-Item (Join-Path C:\\scratch a) | Out-Null", None));
    }

    #[test]
    fn plain_output_flags_and_write_commands_are_refused_on_a_protected_path() {
        let g = locked();
        for command in [
            "cp -T a C:/data/store/a.json",
            "install a C:/data/store/a.json",
            "echo x | sponge C:/data/store/a.json",
            "busybox tee C:/data/store/a.json",
            "busybox cp a C:/data/store/a.json",
            "echo a | xargs touch C:/data/store/a.json",
            "ls | xargs -I{} cp {} C:/data/store/a.json",
            "echo a | xargs tee C:/data/store/a.json",
            "sort -o C:/data/store/a.json f",
            "sort f --output=C:/data/store/a.json",
            "tar -cf C:/data/store/a.json x",
            "tar czf C:/data/store/a.json x",
            "tar --create --file=C:/data/store/a.json x",
            "zip C:/data/store/a.json x",
            "7z a C:/data/store/a.json x",
            "find . -fprint C:/data/store/a.json",
            "sqlite3 x.db \".output C:/data/store/a.json\"",
            "sqlite3 C:/data/store/thor.db \".backup C:/scratch/b\"",
            "git rm C:/data/store/thor.db",
            "git mv a C:/data/store/thor.db",
            "git bundle create C:/data/store/a.json HEAD",
            "git config --file C:/data/store/a.json x y",
            "patch -o C:/data/store/a.json f",
            "openssl rand -out C:/data/store/a.json 8",
            "pandoc x -o C:/data/store/a.json",
            "cp --target-directory=C:/data/store /tmp/owner-prompts.jsonl",
            "cp -l C:/data/store/thor.db C:/scratch/h",
            "cp -s C:/data/store/thor.db C:/scratch/h",
            "uniq x C:/data/store/a.json",
            "ssh -E C:/data/store/a.json host",
            "echo x >> /cygdrive/c/data/store/a.json",
            "echo x >> /mnt/c/data/store/a.json",
        ] {
            assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in ["cp -r a b", "cp -v a C:/scratch/b", "cp -s a b", "uniq x", "ssh -E C:/scratch/log host", "echo x >> /mnt/d/scratch/a.json"] {
            assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in [
            "Start-Transcript -Path C:\\data\\store\\a.json",
            "fsutil hardlink create C:\\data\\store\\a.json C:\\x",
        ] {
            assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
        for command in [
            "cp -T a C:/scratch/x",
            "install a C:/scratch/x",
            "echo x | sponge C:/scratch/x",
            "busybox ls",
            "echo a | xargs -I{} touch C:/scratch/{}",
            "ls | xargs rm",
            "xargs echo",
            "sort -o C:/scratch/x f",
            "sort f",
            "tar -cf C:/scratch/a.tar x",
            "tar -tf C:/data/store/a.tar",
            "tar -xf C:/data/store/b.tar -C C:/scratch",
            "zip C:/scratch/a.zip x",
            "7z a C:/scratch/a.7z x",
            "find . -fprint C:/scratch/o",
            "sqlite3 x.db \".output C:/scratch/o\"",
            "sqlite3 C:/data/store/thor.db \".tables\"",
            "git config --file C:/data/store/a.json --get x",
            "git rm C:/scratch/x",
            "git mv a b",
            "git bundle create C:/scratch/a.bundle HEAD",
            "patch -o C:/scratch/x f",
            "openssl rand -out C:/scratch/x 8",
            "pandoc x -o C:/scratch/x",
        ] {
            assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in ["Start-Transcript -Path C:\\scratch\\a.txt", "fsutil volume diskfree C:"] {
            assert!(!refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
    }

    #[test]
    fn deletes_and_checkouts_the_docs_claim_are_refused_whatever_stands_between() {
        let g = locked();
        for command in [
            "find C:/data/store -name \"owner-*\" -delete",
            "find C:/data/store -exec rm {} \\;",
            "find C:/data/store -name '*.json' -exec rm -f {} +",
            "git checkout HEAD~1 C:/data/store/a.json",
            "git checkout abc1234 C:/data/store/thor.db",
            "git checkout --force C:/data/store/a.json",
            "git checkout-index -f C:/data/store/a.json",
            "git -C C:/data/store checkout-index -a -f",
            "git clone https://example.test/r.git C:/data/store/sub",
            "git checkout-index -a --prefix=C:/data/store/sub/",
        ] {
            assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        // The same plain work, away from the protected folders.
        for command in [
            "find . -name '*.tmp' -delete",
            "find C:/work/project -type f -exec rm {} \\;",
            "git checkout main -- src/x.rs",
            "git checkout HEAD~1 src/x.rs",
            "git checkout -b fix",
            "git checkout --force main",
            "git checkout-index -f src/x.rs",
            "git clone https://example.test/r.git C:/work/sub",
            "git clone https://example.test/r.git",
        ] {
            assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in [
            "Push-Location C:\\data\\store; Set-Content owner-prompts.jsonl x",
            "Set-Location C:\\data\\store; Add-Content thor.db x",
            "Push-Location -Path C:\\data\\store; 'x' | Out-File thor.db",
            "cmd /c cd /d C:\\data\\store & echo x > thor.db",
            "cmd /c \"cd /d C:\\data\\store\" & echo x > owner-prompts.jsonl",
        ] {
            assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
        assert!(refused_in(&g, "Bash", "pushd C:/data/store; echo x > thor.db", Some("C:/work")));
        assert!(refused_in(&g, "Bash", "echo x > \\C:/data/store/a.json", Some("C:/work")));
        for command in ["Push-Location src; Set-Content a.txt x", "Set-Location C:\\work; Add-Content notes.txt x", "cmd /c cd /d C:\\work & echo x > a.txt"] {
            assert!(!refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
        assert!(!refused_in(&g, "Bash", "echo x > \\C:/work/a.txt", Some("C:/work")));
    }

    #[test]
    fn programs_given_with_a_path_and_more_cheap_writers_are_refused() {
        let g = locked();
        for command in [
            "/usr/bin/install a C:/data/store/a.json",
            "/bin/rm C:/data/store/thor.db",
            "/usr/bin/cp a C:/data/store/a.json",
            "C:\\Windows\\System32\\robocopy.exe C:\\data\\store C:\\scratch\\x /MOVE",
            "robocopy C:\\data\\store x /MOV",
            "echo C:/data/store/thor.db | xargs rm",
            "echo C:/data/store/a.json | xargs touch",
            "printf C:/data/store/a.json | xargs cp x",
            "ed C:/data/store/a.json",
            "ex C:/data/store/a.json",
            "vim -es C:/data/store/a.json",
            "vi -Es C:/data/store/a.json",
            "expand a.cab C:/data/store/a.json",
            "makecab a.txt C:/data/store/a.json",
            "forfiles /p C:\\data\\store /c \"cmd /c del @file\"",
            "for f in a b; do rm C:/data/store/thor.db; done",
            "if true; then echo x > C:/data/store/a.json; fi",
        ] {
            assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in [
            "Start-BitsTransfer -Source http://example.test/x -Destination C:\\data\\store\\a.json",
            "(New-Object Net.WebClient).DownloadFile('http://example.test/x', 'C:\\data\\store\\a.json')",
            "cmd /c rename C:\\data\\store\\thor.db x",
            "cmd /c ren C:\\data\\store\\thor.db x",
            "for /f %i in (list.txt) do copy x C:\\data\\store\\a.json",
            "forfiles /p C:\\data\\store /c \"cmd /c del @file\"",
        ] {
            assert!(refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
        for command in [
            "/usr/bin/install a C:/scratch/a",
            "/bin/rm C:/scratch/a",
            "robocopy a b /MOVE",
            "robocopy C:\\scratch\\a C:\\scratch\\b /MOV",
            "robocopy C:\\data\\store C:\\scratch\\x /E",
            "echo C:/scratch/a | xargs rm",
            "echo a | xargs touch",
            "ed notes.txt",
            "vim -es notes.txt",
            "vim notes.txt",
            "expand a.cab b.txt",
            "makecab a.txt b.cab",
            "forfiles /p C:\\scratch /c \"cmd /c del @file\"",
            "for f in a b; do rm C:/scratch/$f; done",
            "xargs -n1 echo",
        ] {
            assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in [
            "(New-Object Net.WebClient).DownloadFile('http://example.test/x', 'C:\\scratch\\a.json')",
            "Start-BitsTransfer -Source http://example.test/x -Destination C:\\scratch\\a",
            "for /f %i in (list.txt) do copy x C:\\scratch\\a",
            "cmd /c ren a.txt b.txt",
        ] {
            assert!(!refused_in(&g, "PowerShell", command, Some("C:/work")), "{command}");
        }
    }

    /// `xargs rm <<EOF` takes the heredoc's words as its arguments, as `echo <file> | xargs rm` does.
    #[test]
    fn xargs_fed_by_a_heredoc_removes_what_the_heredoc_names() {
        let g = locked();
        for command in [
            "xargs rm <<EOF\nC:/data/store/thor.db\nEOF",
            "xargs rm <<'EOF'\nC:/scratch/a\nC:/data/store/thor.db\nEOF",
            "cd /x && xargs -n1 rm <<-EOF\n\tC:/data/store/thor.db\n\tEOF",
            "xargs touch <<EOF\nC:/data/store/a.json\nEOF",
        ] {
            assert!(refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
        for command in [
            "xargs rm <<EOF\nC:/scratch/a\nEOF",
            "xargs echo <<EOF\nC:/data/store/thor.db\nEOF",
            "xargs -n1 echo <<EOF\nC:/data/store/thor.db\nEOF",
            "cat > notes.txt <<EOF\nC:/data/store/thor.db\nEOF",
        ] {
            assert!(!refused_in(&g, "Bash", command, Some("C:/work")), "{command}");
        }
    }

    /// A file object kept in a variable or handed through a pipe is the same file as in
    /// `(Get-Item <file>).Delete()`.
    #[test]
    fn a_method_write_through_a_variable_or_a_pipe_is_refused() {
        let ps = |command: &str| refusal(&guard(), "PowerShell", Some(&serde_json::json!({ "command": command })), None).is_some();
        for command in [
            "$f = Get-Item 'C:/data/store/thor.db'; $f.Delete()",
            "$f = (Get-Item 'C:/data/store/thor.db')\n$f.Delete()",
            "$f = gi 'C:/data/store/thor.db'; $f.MoveTo('C:/scratch/gone.db')",
            "$f = [IO.FileInfo]::new('C:/data/store/thor.db'); $f.OpenWrite()",
            "$f = Get-Item 'C:/data/store/thor.db'; $f.CopyTo($dest)",
            "Get-Item 'C:/data/store/thor.db' | ForEach-Object { $_.Delete() }",
            "Get-Item 'C:/data/store/thor.db' | % { $_.Delete() }",
            "gi 'C:/data/store/thor.db' | Foreach { $_.MoveTo('C:/scratch/x') }",
        ] {
            assert!(ps(command), "must be refused: {command}");
        }
        for command in [
            "$f = Get-Item 'C:/scratch/old.txt'; $f.Delete()",
            "Get-Item 'C:/scratch/old.txt' | ForEach-Object { $_.Delete() }",
            "$f = Get-Item 'C:/data/store/thor.db'; $f.Length",
            "$f = Get-Item 'C:/data/store/thor.db'; $f.CopyTo('C:/scratch/copy.db')",
            "Get-Item 'C:/data/store/thor.db' | ForEach-Object { $_.Length }",
            "$f = Get-Item 'C:/data/store/thor.db'; $g = Get-Item 'C:/scratch/old.txt'; $g.Delete()",
        ] {
            assert!(!ps(command), "must stay free: {command}");
        }
    }

    #[test]
    fn the_hook_guard_keeps_the_two_record_names_and_their_globs() {
        // What the hook builds: the real folders plus the name lock in the memory's folder.
        let g = guard().and_name_lock_in_store(&["owner-prompts.jsonl", "unpin-owner-go.json"]);
        assert!(refused_in(&g, "Bash", "find C:/data/store -name \"owner-*\" -delete", Some("C:/work")));
        assert!(refused_in(&g, "PowerShell", "gci C:\\data\\store -Filter owner* | Remove-Item", Some("C:/work")));
        assert!(refused_in(&g, "Bash", "echo x >> C:/data/store/owner-p*", Some("C:/work")));
        assert!(!refused_in(&g, "Bash", "echo x >> C:/work/owner-p*", Some("C:/work")));
    }

    #[test]
    fn a_home_cd_a_line_continuation_and_a_relative_target_in_a_protected_folder_are_seen() {
        let mut g = guard_with_variables();
        g.programs_dir = Some("c:/users/alex/thor2/bin".to_string());
        let sh = |c: &str, cwd: &str| refused_in(&g, "Bash", c, Some(cwd));
        // 3. A bare cd goes home; relative targets then read from there.
        assert!(sh("cd; echo x > .claude/projects/p/s.jsonl", "C:/work"));
        assert!(sh("cd ~; echo x >> .claude/projects/p/s.jsonl", "C:/work"));
        assert!(refused_in(&g, "PowerShell", "Set-Location ~; Add-Content .claude\\projects\\p\\s.jsonl x", Some("C:/work")));
        assert!(!sh("cd; echo x > notes.txt", "C:/work"));
        // A folder given by an unknown variable may be the memory's: the name lock holds.
        let lock = locked();
        assert!(refused_in(&lock, "Bash", "echo x > $STOREDIR/owner-prompts.jsonl", Some("C:/work")));
        assert!(!refused_in(&lock, "Bash", "echo x > $WORK/notes.txt", Some("C:/work")));
        assert!(!sh("cd ~; echo x > .claude/settings.json", "C:/work"));
        // 4. A continuation between a redirect and its target.
        assert!(sh("echo x >\\\nC:/data/store/a.json", "C:/work"));
        assert!(refused_in(&g, "PowerShell", "'x' | Out-File -FilePath `\nC:\\data\\store\\a.json", Some("C:/work")));
        assert!(!sh("echo x >\\\nC:/scratch/a.json", "C:/work"));
        // 5. After a cd into a protected folder a writer with a relative or variable-built target writes inside.
        assert!(sh("cd C:/Users/alex/thor2/bin || exit 1; for n in serve mcp; do cp \"$src\" \"$n.new.exe\"; mv \"$n.new.exe\" \"$n.exe\"; done", "C:/work"));
        assert!(sh("cd C:/Users/alex/thor2/bin && cp x serve.exe", "C:/work"));
        assert!(sh("cd C:/data/store && echo x > session-watermark.json", "C:/work"));
        assert!(sh("cd C:/data/store && cp \"$f\" \"$n.json\"", "C:/work"));
        assert!(sh("cd C:/Users/alex/thor2/bin && rm old.exe && tee x.exe < y", "C:/work"));
        assert!(refused_in(&g, "PowerShell", "cd C:\\Users\\alex\\thor2\\bin; Copy-Item a b.exe; Set-Content c.exe x", Some("C:/work")));
        // Reading programs after such a cd, and an absolute target elsewhere, stay free.
        for command in [
            "cd C:/Users/alex/thor2/bin && ./serve.exe --version",
            "cd C:/Users/alex/thor2/bin && ls",
            "cd C:/Users/alex/thor2/bin && cat serve.log",
            "cd C:/Users/alex/thor2/bin && sha256sum *",
            "cd C:/Users/alex/thor2/bin && cp serve.exe C:/scratch/serve.exe",
            "cd C:/Users/alex/thor2/bin && echo x > C:/scratch/out.txt",
            "cd C:/data/store && echo x > notes.txt",
            "cd C:/data/store && ls && cat thor.db > C:/scratch/copy.db",
            "cd C:/work && cp a \"$n.new.exe\"",
            "cd C:/Users/alex/thor2/bin && ./serve.exe doctor > \"$S/out.txt\"",
            "cd C:/Users/alex/thor2/bin; cp \"$SRC/serve.exe\" $DEST/serve.copy",
        ] {
            assert!(!sh(command, "C:/work"), "{command}");
        }
    }

    #[test]
    fn a_second_positional_destination_and_an_expand_folder_are_refused() {
        let g = guard();
        assert!(refused_in(&g, "PowerShell", "Start-BitsTransfer http://example.test/x C:\\data\\store\\a.json", None));
        assert!(refused_in(&g, "PowerShell", "expand -F:* a.cab C:\\data\\store", None));
        assert!(refused_in(&g, "Bash", "expand -F:* a.cab C:/data/store", None));
        assert!(!refused_in(&g, "PowerShell", "Start-BitsTransfer http://example.test/x C:\\scratch\\a.json", None));
        assert!(!refused_in(&g, "PowerShell", "expand -F:* a.cab C:\\scratch\\out", None));
    }

    /// Not run by default: like `replay_the_real_calls`, but over the real-calls file itself
    /// (THOR_REPLAY_FILE, one JSON row per call: `k`, `tool`, `in`, `cwd`, `ok`).
    #[test]
    #[ignore]
    fn replay_the_real_calls_file() {
        let var = |n: &str| std::env::var(n).unwrap_or_default();
        let g = Protected::new(
            Some(Path::new(&var("THOR_REPLAY_STORE"))),
            Some(Path::new(&var("THOR_REPLAY_PROGRAMS"))),
            &[PathBuf::from(var("THOR_REPLAY_CLAUDE"))],
        )
        .and_name_lock_in_store(&["owner-prompts.jsonl", "unpin-owner-go.json"]);
        let text = std::fs::read_to_string(var("THOR_REPLAY_FILE")).unwrap_or_default();
        let (mut total, mut refused) = (0, 0);
        for line in text.lines().filter(|l| l.contains("\"k\":\"c\"")) {
            let Ok(row) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            let tool = row["tool"].as_str().unwrap_or("");
            total += 1;
            let cwd = row["cwd"].as_str();
            if refusal(&g, tool, row.get("in"), cwd).is_some() {
                refused += 1;
                println!("REFUSED ok={} {} {}", row["ok"], tool, row["in"].to_string().chars().take(400).collect::<String>());
            }
        }
        println!("calls {total}, refused {refused}");
    }

    #[test]
    fn reading_copying_away_and_ordinary_commands_are_free() {
        for command in [
            "cat C:/data/store/thor.db",
            "cp C:/data/store/thor.db C:/scratch/copy.db",
            "Copy-Item C:\\data\\store\\thor.db -Destination C:\\scratch\\thor.db",
            "cp C:/data/store/thor.db C:/data/store/thor.db-wal C:/data/store/thor.db-shm /tmp/copy/",
            "ls C:/data/store > C:/scratch/listing.txt",
            "grep -c user C:/Users/alex/.claude/projects/p/s.jsonl",
            "echo x > C:/work/acme-shop/out.txt",
            "git checkout -b fix && git restore src/main.rs",
            "sed -n '1,5p' C:/data/store/a.json",
            "cargo build 2>&1 | tail -3",
            "echo done 2>&1 >/dev/null",
            "C:/tools/thor2/bin/serve.exe --db C:/data/store/thor.db doctor",
            "rm -rf C:/scratch/old",
            "echo 'mention C:/data/store/thor.db in a note' > C:/scratch/n.txt",
        ] {
            assert!(!shell(command), "{command}");
        }
    }
}
