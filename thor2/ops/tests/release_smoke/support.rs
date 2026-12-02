use super::*;

/// The programs a release ships. Kept equal to SHIPPED_BINS in
/// Github/workflows/release.yml - the first step below fails when they drift.
pub(crate) const SHIPPED_BINS: &[&str] = &[
    "install", "doctor", "serve", "mcp", "codeindex", "backup", "sync", "migrate", "backfill_teeth",
];

/// The four hooks AGENTS.md promises (see `ops::install::standard_hooks`).
pub(crate) const HOOK_EVENTS: &[&str] = &["SessionStart", "PreToolUse", "UserPromptSubmit", "Stop"];

/// The tools AGENTS.md names as the ones setup needs.
pub(crate) const SETUP_TOOLS: &[&str] = &[
    "remember", "revise", "lookup", "get", "history", "status", "retract", "mark", "search_code", "where_used",
    "outline",
];

/// The command the smoke note is bound to: the note comes back right before a
/// call that runs it.
pub(crate) const SMOKE_COMMAND: &str = "marmalade-tool";

/// A semantic `serve` or `mcp` is over 20 MB (README: "Build it").
pub(crate) const SEMANTIC_SIZE_FLOOR: u64 = 20 * 1024 * 1024;

/// A string only a program with meaning search compiled in carries.
pub(crate) const SEMANTIC_MARKER: &[u8] = b"fastembed";

pub(crate) const STEP_TIMEOUT: Duration = Duration::from_secs(180);

pub(crate) type StepResult = Result<String, String>;

pub(crate) struct Output {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

impl Output {
    pub(crate) fn ok(&self) -> bool {
        self.code == Some(0)
    }

    pub(crate) fn describe(&self) -> String {
        format!("exit {:?}\nstdout:\n{}\nstderr:\n{}", self.code, self.stdout.trim_end(), self.stderr.trim_end())
    }
}

/// Run `cmd` to completion or kill it after `limit`. `stdin` is written, then
/// closed, so a program that reads to EOF finishes.
pub(crate) fn run(mut cmd: Command, stdin: Option<&str>, limit: Duration) -> Result<Output, String> {
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("could not start {:?}: {e}", cmd.get_program()))?;
    if let Some(text) = stdin {
        let mut pipe = child.stdin.take().expect("stdin was piped");
        pipe.write_all(text.as_bytes()).map_err(|e| format!("could not write stdin: {e}"))?;
    }
    let stdout = drain(child.stdout.take().expect("stdout was piped"));
    let stderr = drain(child.stderr.take().expect("stderr was piped"));
    let deadline = Instant::now() + limit;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{:?} did not finish within {}s and was killed", cmd.get_program(), limit.as_secs()));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    Ok(Output { code: status.code(), stdout: stdout.recv().unwrap_or_default(), stderr: stderr.recv().unwrap_or_default() })
}

pub(crate) fn drain<R: Read + Send + 'static>(mut reader: R) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = reader.read_to_end(&mut bytes);
        let _ = tx.send(String::from_utf8_lossy(&bytes).to_string());
    });
    rx
}

/// Split a hook command the way the installer writes it:
/// `"<exe>" --db "<db>" hook`. Quotes group, nothing else is special.
pub(crate) fn hook_parts(hook: &Value) -> Option<Vec<String>> {
    let command = hook["command"].as_str()?;
    match hook["args"].as_array() {
        Some(args) => {
            let mut parts = vec![command.to_string()];
            parts.extend(args.iter().filter_map(|a| a.as_str().map(str::to_string)));
            Some(parts)
        }
        None => Some(split_command(command)),
    }
}

pub(crate) fn split_command(command: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in command.chars() {
        match ch {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

pub(crate) fn same_path(a: &str, b: &Path) -> bool {
    let norm = |s: &str| s.replace('\\', "/").trim_end_matches('/').to_lowercase();
    norm(a) == norm(&b.display().to_string())
}

pub(crate) struct Smoke {
    /// Everything below lives in here and goes away with it.
    pub(crate) root: tempfile::TempDir,
    pub(crate) bin_dir: PathBuf,
    pub(crate) expect_semantic: bool,
    /// What the first install printed, for the steps that cross-check it.
    pub(crate) first_install: RefCell<String>,
}

impl Smoke {
    pub(crate) fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }
    /// Where a user unpacks the download: one folder where it can stay.
    pub(crate) fn unpacked(&self) -> PathBuf {
        self.root.path().join("unpacked")
    }
    /// A folder that is not a git checkout, for steps that run "anywhere".
    pub(crate) fn elsewhere(&self) -> PathBuf {
        self.root.path().join("elsewhere")
    }
    pub(crate) fn settings(&self) -> PathBuf {
        self.home().join(".claude").join("settings.json")
    }
    pub(crate) fn mcp_json(&self) -> PathBuf {
        self.home().join(".claude.json")
    }
    pub(crate) fn db(&self) -> PathBuf {
        self.home().join("data").join("thor.db")
    }
    pub(crate) fn exe(&self, name: &str) -> PathBuf {
        self.unpacked().join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    /// A packaged program, running as a new user with nothing of ours around.
    pub(crate) fn command(&self, name: &str) -> Command {
        let home = self.home();
        let mut cmd = Command::new(self.exe(name));
        cmd.current_dir(self.elsewhere());
        cmd.env("HOME", &home).in_home(&home);
        cmd.env("LOCALAPPDATA", home.join("localappdata")).env("APPDATA", home.join("appdata"));
        cmd.env("XDG_DATA_HOME", home.join("xdg-data")).env("XDG_CONFIG_HOME", home.join("xdg-config"));
        cmd.env("GIT_CONFIG_GLOBAL", home.join(".gitconfig")).env("GIT_CONFIG_NOSYSTEM", "1");
        cmd
    }

    /// The one install command a new user runs, naming the three paths it
    /// writes so none of them is guessed.
    pub(crate) fn install(&self, cwd: &Path) -> Result<Output, String> {
        self.install_with(cwd, &[])
    }

    /// `install` plus extra flags (`--topic`, for a plain folder).
    pub(crate) fn install_with(&self, cwd: &Path, extra: &[&str]) -> Result<Output, String> {
        let mut cmd = self.command("install");
        cmd.current_dir(cwd)
            .arg("--settings")
            .arg(self.settings())
            .arg("--mcp-json")
            .arg(self.mcp_json())
            .arg("--db")
            .arg(self.db())
            .args(extra);
        run(cmd, None, STEP_TIMEOUT)
    }

    pub(crate) fn read_json(&self, path: &Path) -> Result<Value, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{} is not valid JSON: {e}", path.display()))
    }
}
