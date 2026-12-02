use super::*;

impl Smoke {
    pub(crate) fn step_shipped_list_matches_release_workflow(&self) -> StepResult {
        let workflow = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/release.yml");
        let Ok(text) = std::fs::read_to_string(&workflow) else {
            return Ok("no release.yml beside this checkout, nothing to compare".to_string());
        };
        let line = text
            .lines()
            .find(|l| l.trim_start().starts_with("SHIPPED_BINS:"))
            .ok_or("release.yml has no SHIPPED_BINS line")?;
        let mut theirs: Vec<&str> = line.split_once(':').unwrap().1.split_whitespace().collect();
        let mut ours: Vec<&str> = SHIPPED_BINS.to_vec();
        theirs.sort_unstable();
        ours.sort_unstable();
        if theirs == ours {
            Ok(format!("{} programs, same as release.yml", ours.len()))
        } else {
            Err(format!("SHIPPED_BINS differs: release.yml has {theirs:?}, this test has {ours:?}"))
        }
    }

    /// Unpack: copy exactly the shipped programs into a fresh folder, as
    /// install.sh and install.ps1 do, and make each one start.
    pub(crate) fn step_unpack_and_start(&self) -> StepResult {
        std::fs::create_dir_all(self.unpacked()).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(self.elsewhere()).map_err(|e| e.to_string())?;
        let mut missing = Vec::new();
        for name in SHIPPED_BINS {
            let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
            let from = self.bin_dir.join(&file);
            if from.is_file() {
                std::fs::copy(&from, self.unpacked().join(&file)).map_err(|e| format!("copy {file}: {e}"))?;
            } else {
                missing.push(file);
            }
        }
        if !missing.is_empty() {
            return Err(format!("not in {}: {}", self.bin_dir.display(), missing.join(", ")));
        }
        let want = env!("CARGO_PKG_VERSION");
        let mut wrong = Vec::new();
        for name in SHIPPED_BINS {
            let mut cmd = self.command(name);
            cmd.arg("--version");
            match run(cmd, None, Duration::from_secs(60)) {
                Ok(out) if out.ok() && out.stdout.contains(want) => {}
                Ok(out) => wrong.push(format!("{name}: {}", out.describe())),
                Err(e) => wrong.push(format!("{name}: {e}")),
            }
        }
        if wrong.is_empty() {
            Ok(format!("{} programs start and report {want}", SHIPPED_BINS.len()))
        } else {
            Err(wrong.join("\n"))
        }
    }

    /// The semantic build. A plain build starts and answers, and quietly
    /// returns nothing for meaning search - so look inside the files. The
    /// marker is only in the programs that embed text (the others link the
    /// ONNX runtime either way); doctor says its own mode in its own report,
    /// which the doctor step checks.
    pub(crate) fn step_semantic_build(&self) -> StepResult {
        // `--features serve/semantic` once built mcp and sync without it while
        // they were still over 20 MB, so every embedding program is checked.
        const SEARCHING: &[&str] = &["serve", "mcp", "sync"];
        let mut problems = Vec::new();
        for name in SEARCHING {
            let path = self.exe(name);
            let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let has_marker = bytes.windows(SEMANTIC_MARKER.len()).any(|w| w == SEMANTIC_MARKER);
            if has_marker != self.expect_semantic {
                problems.push(format!(
                    "{name} {} meaning search (expected {})",
                    if has_marker { "has" } else { "lacks" },
                    if self.expect_semantic { "yes" } else { "no" }
                ));
            }
            if self.expect_semantic && *name != "sync" && (bytes.len() as u64) < SEMANTIC_SIZE_FLOOR {
                problems.push(format!("{name} is {} bytes, under the 20 MB a semantic build reaches", bytes.len()));
            }
        }
        if problems.is_empty() {
            Ok(format!(
                "{} build: {} carry the marker as expected",
                if self.expect_semantic { "semantic" } else { "plain" },
                SEARCHING.join(", ")
            ))
        } else {
            Err(problems.join("; "))
        }
    }

    /// `install` from a plain folder, as the very first thing a user does.
    pub(crate) fn step_install(&self) -> StepResult {
        let out = self.install(&self.elsewhere())?;
        if !out.ok() {
            return Err(out.describe());
        }
        if !out.stdout.contains("+ created a memory") {
            return Err(format!("the first install did not say it created a memory:\n{}", out.stdout));
        }
        if out.stdout.contains("  ! ") || out.stdout.contains("\n! ") {
            return Err(format!("install printed a warning line:\n{}", out.stdout));
        }
        *self.first_install.borrow_mut() = out.stdout;
        Ok("exit 0, memory created, no warning lines".to_string())
    }

    pub(crate) fn step_hooks_written(&self) -> StepResult {
        let settings = self.read_json(&self.settings())?;
        let mut checked = 0;
        for event in HOOK_EVENTS {
            let groups = settings["hooks"][event]
                .as_array()
                .ok_or_else(|| format!("settings.json has no hooks.{event} list"))?;
            let parts = groups
                .iter()
                .flat_map(|g| g["hooks"].as_array().into_iter().flatten())
                .filter_map(hook_parts)
                .find(|p| p.last().is_some_and(|w| w == "hook"))
                .ok_or_else(|| format!("hooks.{event} has no hook command"))?;
            let command = parts.join(" ");
            let exe = parts.first().ok_or_else(|| format!("hooks.{event} command is empty"))?;
            if !Path::new(exe).is_file() {
                return Err(format!("hooks.{event} calls {exe}, which does not exist"));
            }
            if !same_path(exe, &self.exe("serve")) {
                return Err(format!("hooks.{event} calls {exe}, not the unpacked serve"));
            }
            let db_pos = parts.iter().position(|p| p == "--db").ok_or("hook command has no --db")?;
            if !parts.get(db_pos + 1).is_some_and(|d| same_path(d, &self.db())) {
                return Err(format!("hooks.{event} names another store: {command}"));
            }
            checked += 1;
        }
        Ok(format!("{checked} hooks, each pointing at the unpacked serve and the new store"))
    }

    pub(crate) fn step_tool_server_written(&self) -> StepResult {
        let config = self.read_json(&self.mcp_json())?;
        let entry = &config["mcpServers"]["thor"];
        let command = entry["command"].as_str().ok_or("no mcpServers.thor.command in the MCP file")?;
        if !Path::new(command).is_file() {
            return Err(format!("the tool server entry calls {command}, which does not exist"));
        }
        if !same_path(command, &self.exe("mcp")) {
            return Err(format!("the tool server entry calls {command}, not the unpacked mcp"));
        }
        let args: Vec<&str> = entry["args"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let named = args.iter().position(|a| *a == "--db").and_then(|i| args.get(i + 1));
        if !named.is_some_and(|d| same_path(d, &self.db())) {
            return Err(format!("the tool server entry does not name the new store: {args:?}"));
        }
        Ok("mcp entry points at the unpacked mcp and the new store".to_string())
    }

    /// What a fresh store must hold, and the files install puts beside it.
    pub(crate) fn step_seeded(&self) -> StepResult {
        if !self.db().is_file() {
            return Err(format!("no store at {}", self.db().display()));
        }
        let said: u32 = self
            .first_install
            .borrow()
            .split("put ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
            .ok_or("the first install never said how many starting notes it put in the memory")?;
        let mut cmd = self.command("serve");
        cmd.arg("--db").arg(self.db()).arg("status");
        let out = run(cmd, None, Duration::from_secs(60))?;
        if !out.ok() {
            return Err(out.describe());
        }
        // The starting notes are rules and pinned orientations; install counts both.
        let count = |kind: &str| -> Option<u32> {
            out.stdout.lines().find_map(|l| l.strip_prefix(kind)?.trim().parse().ok())
        };
        let rules = count("Rule").ok_or_else(|| format!("serve status shows no Rule count:\n{}", out.stdout))?;
        let orientations =
            count("Orientation").ok_or_else(|| format!("serve status shows no Orientation count:\n{}", out.stdout))?;
        if said == 0 || rules + orientations != said {
            return Err(format!(
                "install said it put {said} notes in, the store holds {rules} rules and {orientations} orientations"
            ));
        }
        let rulebook = self.db().parent().unwrap().join("guard-response-rulebook.json");
        if !rulebook.is_file() {
            return Err(format!("no response-guard rulebook at {}", rulebook.display()));
        }
        let eval = self.home().join(".claude").join("commands").join("thor-eval.md");
        if !eval.is_file() {
            return Err(format!("no /thor-eval command at {}", eval.display()));
        }
        let gitconfig = std::fs::read_to_string(self.home().join(".gitconfig")).unwrap_or_default();
        if !gitconfig.contains("hooksPath") {
            return Err("core.hooksPath did not land in the sandbox's own git config".to_string());
        }
        Ok(format!("{said} seeded notes in the store, plus the rulebook, /thor-eval and the git hooks"))
    }

    /// The doctor check of the install guide. One plain line per part: the version, the chain, the
    /// notes, and the search mode, which has to match what was built.
    pub(crate) fn step_doctor(&self) -> StepResult {
        let mut cmd = self.command("doctor");
        // A model folder that is not there: a new user has none, and doctor
        // must say so plainly instead of failing.
        cmd.arg("--db").arg(self.db()).arg("--model-dir").arg(self.home().join("no-model"));
        let out = run(cmd, None, STEP_TIMEOUT)?;
        if !out.ok() {
            return Err(out.describe());
        }
        let expected = [
            format!("doctor {}", env!("CARGO_PKG_VERSION")),
            "memory store:".to_string(),
            "chain intact".to_string(),
            "falsifiers:".to_string(),
            "pinned:".to_string(),
            "semantic search:".to_string(),
        ];
        let missing: Vec<&String> = expected.iter().filter(|e| !out.stdout.contains(e.as_str())).collect();
        if !missing.is_empty() {
            return Err(format!("doctor never said {missing:?}:\n{}", out.stdout));
        }
        let mode = out.stdout.lines().find(|l| l.starts_with("semantic search:")).unwrap_or_default();
        let compiled_out = mode.contains("not compiled");
        if compiled_out == self.expect_semantic {
            return Err(format!(
                "doctor's own build is {}, expected {}: {mode}",
                if compiled_out { "plain" } else { "semantic" },
                if self.expect_semantic { "semantic" } else { "plain" }
            ));
        }
        let lines = out.stdout.lines().filter(|l| !l.trim().is_empty()).count();
        Ok(format!("exit 0, {lines} report lines, search mode as built"))
    }

    /// A second run is a no-op: the same two files byte for byte, and no
    /// line that says something was added.
    pub(crate) fn step_install_is_idempotent(&self) -> StepResult {
        let before = (std::fs::read(self.settings()), std::fs::read(self.mcp_json()));
        let out = self.install(&self.elsewhere())?;
        if !out.ok() {
            return Err(out.describe());
        }
        let after = (std::fs::read(self.settings()), std::fs::read(self.mcp_json()));
        if before.0.is_err() || before.1.is_err() {
            return Err("settings.json or the MCP file went missing".to_string());
        }
        if before.0.ok() != after.0.ok() {
            return Err("the second install changed settings.json".to_string());
        }
        if before.1.ok() != after.1.ok() {
            return Err("the second install changed the MCP file".to_string());
        }
        let added: Vec<&str> = out.stdout.lines().filter(|l| l.starts_with("+ ")).collect();
        if !added.is_empty() {
            return Err(format!("the second install still added things: {added:?}"));
        }
        Ok("exit 0, both files byte-identical, nothing added".to_string())
    }

    /// The project install of the install guide: run install again from inside a project folder.
    pub(crate) fn step_project_install(&self) -> StepResult {
        let repo = self.root.path().join("smoke-project");
        std::fs::create_dir_all(&repo).map_err(|e| e.to_string())?;
        std::fs::write(repo.join("main.rs"), "fn main() { println!(\"smoke\"); }\n").map_err(|e| e.to_string())?;
        for args in [
            vec!["init", "--quiet"],
            vec!["add", "-A"],
            vec!["-c", "user.name=smoke", "-c", "user.email=smoke@example.invalid", "commit", "--quiet", "-m", "initial"],
        ] {
            let mut cmd = Command::new("git");
            cmd.arg("-C").arg(&repo).args(&args).env("GIT_CONFIG_GLOBAL", self.home().join(".gitconfig"));
            cmd.env("GIT_CONFIG_NOSYSTEM", "1");
            let out = run(cmd, None, Duration::from_secs(60))?;
            if !out.ok() {
                return Err(format!("git {args:?} failed: {}", out.describe()));
            }
        }
        let out = self.install(&repo)?;
        if !out.ok() {
            return Err(out.describe());
        }
        for promised in ["read this project's code", "+ registered"] {
            if !out.stdout.contains(promised) {
                return Err(format!("install inside a project never said {promised:?}:\n{}", out.stdout));
            }
        }
        Ok("project code read and its working copy registered".to_string())
    }
}
