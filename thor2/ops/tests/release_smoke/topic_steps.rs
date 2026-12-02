use super::*;

impl Smoke {
    // ------------------------------------------------ a plain topic folder
    //
    // The walk a person makes who wants THOR for a SUBJECT, not for code
    // (AGENTS.md 5b): a plain folder with notes and a PDF in it, no git
    // anywhere. Each step is one thing that could stop them.

    pub(crate) fn topic(&self) -> PathBuf {
        self.root.path().join("Documents").join("Kitchen renovation")
    }

    /// `install --topic` in the plain folder: it works, it is said in plain
    /// words, the folder gets exactly one new file, and nothing mentions code
    /// that could not be read.
    pub(crate) fn step_topic_install(&self) -> StepResult {
        let topic = self.topic();
        std::fs::create_dir_all(topic.join("PDFs")).map_err(|e| e.to_string())?;
        std::fs::write(topic.join("notes.txt"), "Quote from the builder. Tiles ordered at Tilehouse.\n").map_err(|e| e.to_string())?;
        std::fs::write(topic.join("PDFs").join("quote.pdf"), "%PDF-1.4 fixture\n").map_err(|e| e.to_string())?;
        let out = self.install_with(&topic, &["--topic"])?;
        if !out.ok() {
            return Err(out.describe());
        }
        for promised in ["is now a topic", "Kitchen renovation"] {
            if !out.stdout.contains(promised) {
                return Err(format!("install --topic never said {promised:?}:\n{}", out.stdout));
            }
        }
        for forbidden in ["could not be read", "REFUSED", "not a git", "  ! ", "\n! "] {
            if out.stdout.contains(forbidden) || out.stderr.contains(forbidden) {
                return Err(format!("install --topic printed {forbidden:?}:\n{}\n{}", out.stdout, out.stderr));
            }
        }
        let mut names: Vec<String> = std::fs::read_dir(&topic)
            .map_err(|e| e.to_string())?
            .map(|e| e.map(|e| e.file_name().to_string_lossy().to_string()).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        names.sort();
        if names != [".thor-project", "PDFs", "notes.txt"] {
            return Err(format!("the topic folder holds {names:?}, expected only one new file beside the user's own"));
        }
        let again = self.install_with(&topic, &["--topic"])?;
        if !again.ok() || again.stdout.lines().any(|l| l.starts_with("+ ")) {
            return Err(format!("a second `install --topic` changed something:\n{}", again.stdout));
        }
        let broad = self.install_with(&self.home(), &["--topic"])?;
        if broad.ok() || !broad.stderr.contains("too broad to be one topic") || self.home().join(".thor-project").exists() {
            return Err(format!("the home folder was not refused as a topic:\n{}", broad.describe()));
        }
        Ok("registered without git, one file added, second run quiet, home folder refused".to_string())
    }

    /// Doctor, run from inside the topic, opens with plain OK lines.
    pub(crate) fn step_topic_doctor(&self) -> StepResult {
        let mut cmd = self.command("doctor");
        cmd.current_dir(self.topic()).arg("--db").arg(self.db());
        let out = run(cmd, None, STEP_TIMEOUT)?;
        if !out.ok() {
            return Err(out.describe());
        }
        let head: Vec<&str> = out.stdout.lines().take(12).collect();
        let head = head.join("\n");
        for promised in [
            "OK: your memory file is there",
            "OK: THOR is connected to Claude Code.",
            "OK: your assistant can save notes.",
            "OK: this folder has its own memory, under the name 'Kitchen renovation'.",
        ] {
            if !head.contains(promised) {
                return Err(format!("doctor's opening lines never said {promised:?}:\n{head}"));
            }
        }
        if out.stdout.contains("NOT USABLE") {
            return Err(format!("doctor called the topic's working copy unusable:\n{}", out.stdout));
        }
        Ok("opens with a plain summary, all OK".to_string())
    }

    /// A note filed under the topic through the packaged `mcp`, started in the
    /// topic folder, comes back at session start in that folder - and not in
    /// another one.
    pub(crate) fn step_topic_memory_is_its_own(&self, token: &str) -> StepResult {
        self.remember_in(&self.topic(), "smoke-topic-note", token, Some("Kitchen renovation"))?;
        // A note bound to a subject is not part of the start of every conversation: it comes
        // with a message in that subject's folder that shares a word with it.
        let prompt = "Which note did the release smoke test store?";
        self.prompt_in(&self.topic(), prompt, token)
            .map_err(|why| format!("the topic's note was not brought back in the topic's own folder: {why}"))?;
        // The same message in another folder must not bring it.
        match self.prompt_in(&self.elsewhere(), prompt, token) {
            Ok(_) => Err("the topic's note was served in an unrelated folder".to_string()),
            Err(_) => Ok("filed under the topic's own name, read back through lookup, brought back by a message in that folder and not in another".to_string()),
        }
    }

    /// A typed message sent from `cwd`, expecting the stored note in what the hook adds.
    pub(crate) fn prompt_in(&self, cwd: &Path, prompt: &str, token: &str) -> StepResult {
        let stdout = self.run_hook(
            "UserPromptSubmit",
            cwd,
            json!({
                "hook_event_name": "UserPromptSubmit",
                "session_id": "release-smoke-prompt",
                "cwd": cwd.display().to_string(),
                "prompt": prompt
            }),
        )?;
        let context = serde_json::from_str::<Value>(stdout.trim())
            .ok()
            .and_then(|v| v["hookSpecificOutput"]["additionalContext"].as_str().map(str::to_string))
            .unwrap_or_default();
        if !context.contains(token) {
            return Err(format!("the message did not bring the stored note back. The hook added:\n{context}"));
        }
        Ok(format!("brought back by a message, {} characters of context", context.len()))
    }

    /// What the person sees when the first-session hold stops the turn: the
    /// assistant's own text is untouched and one plain sentence travels
    /// beside it.
    pub(crate) fn step_hold_has_a_plain_line(&self) -> StepResult {
        let stdout = self.run_hook(
            "Stop",
            &self.elsewhere(),
            json!({
                "hook_event_name": "Stop",
                "session_id": "release-smoke-stop",
                "cwd": self.elsewhere().display().to_string(),
                "stop_hook_active": false,
                "last_assistant_message": ""
            }),
        )?;
        let parsed: Value =
            serde_json::from_str(stdout.trim()).map_err(|e| format!("Stop output is not JSON ({e}): {stdout}"))?;
        if parsed["decision"] != json!("block") {
            return Err(format!("a new memory's first turn end was not held:\n{stdout}"));
        }
        let line = parsed["systemMessage"].as_str().ok_or_else(|| format!("the hold carries no plain line:\n{stdout}"))?;
        if !line.contains("finishing its setup") || line.contains('\n') {
            return Err(format!("the plain line is not one plain sentence about setup: {line}"));
        }
        Ok(format!("held, with: {line}"))
    }
}
