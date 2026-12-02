use super::*;

impl Smoke {
    /// A remember through the packaged `mcp`, over stdio JSON-RPC, as the
    /// assistant does it. Returns the unique text it stored.
    pub(crate) fn step_remember_through_mcp(&self, token: &str) -> StepResult {
        self.remember_in(&self.elsewhere(), "smoke-test-note", token, None)
    }

    /// The same, started in `cwd` (a session's own folder) and, for a topic,
    /// filed under that topic's name.
    pub(crate) fn remember_in(&self, cwd: &Path, id: &str, token: &str, project: Option<&str>) -> StepResult {
        let mut cmd = self.command("mcp");
        cmd.current_dir(cwd);
        cmd.arg("--db").arg(self.db()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().map_err(|e| format!("could not start mcp: {e}"))?;
        let result = self.talk_to_mcp(&mut child, id, token, project);
        let _ = child.kill();
        let _ = child.wait();
        result
    }

    pub(crate) fn talk_to_mcp(&self, child: &mut Child, id: &str, token: &str, project: Option<&str>) -> StepResult {
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut send = |message: Value| -> Result<(), String> {
            writeln!(stdin, "{message}").and_then(|_| stdin.flush()).map_err(|e| format!("mcp closed its input: {e}"))
        };
        let reply = |id: u64| -> Result<Value, String> {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let line = rx.recv_timeout(left).map_err(|_| format!("mcp gave no answer to request {id} in 60s"))?;
                if let Ok(value) = serde_json::from_str::<Value>(&line) {
                    if value["id"] == json!(id) {
                        return Ok(value);
                    }
                }
            }
        };

        send(json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-03-26", "capabilities": {},
            "clientInfo": {"name": "release-smoke", "version": "0"}}}))?;
        let init = reply(1)?;
        if init["result"]["serverInfo"].is_null() {
            return Err(format!("initialize answered without serverInfo: {init}"));
        }
        send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;

        send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))?;
        let listed = reply(2)?;
        let names: Vec<&str> =
            listed["result"]["tools"].as_array().into_iter().flatten().filter_map(|t| t["name"].as_str()).collect();
        let missing: Vec<&str> = SETUP_TOOLS.iter().copied().filter(|t| !names.contains(t)).collect();
        if !missing.is_empty() {
            return Err(format!("mcp does not offer {missing:?}; it offers {names:?}"));
        }

        // The way a new user's assistant is told to store a note: bound to a
        // real target (or to the project's own name), never pinned.
        let mut arguments = json!({
            "id": id,
            "kind": "orientation",
            "text": format!("The release smoke test stored this note: {token}."),
            "falsifier": "The smoke test finds this note gone from a fresh store.",
            "targets": [match project {
                Some(project) => json!({"kind": "project", "value": project}),
                None => json!({"kind": "command", "value": SMOKE_COMMAND}),
            }]
        });
        if let Some(project) = project {
            arguments["project"] = json!(project);
        }
        send(json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
            "name": "remember",
            "arguments": arguments}}))?;
        let stored = reply(3)?;
        let text = stored["result"]["content"][0]["text"].as_str().unwrap_or("").to_string();
        if stored["error"].is_object() || stored["result"]["isError"] == json!(true) {
            return Err(format!("remember was refused: {stored}"));
        }
        // A refusal does not set isError: read the words.
        if !text.starts_with("stored") {
            return Err(format!("remember did not answer 'stored': {text}"));
        }
        // Read it back through the same tool server.
        send(json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "lookup",
            "arguments": {"query": token}}}))?;
        let found = reply(4)?;
        let found_text = found["result"]["content"][0]["text"].as_str().unwrap_or("");
        if !found_text.contains(id) {
            return Err(format!("lookup never found the stored note {id}: {found_text}"));
        }
        Ok(format!("{} tools offered, remember answered: {}", names.len(), text.lines().next().unwrap_or("")))
    }

    /// AGENTS.md "Checking it": `serve session-start`, the command a fresh
    /// agent runs before the restart, must list the notes the next
    /// conversation is handed - among them the setup note that carries the
    /// defaults, which is what lets a session that never read AGENTS.md
    /// finish the first session without asking anything.
    pub(crate) fn step_session_start_preview(&self) -> StepResult {
        let mut cmd = self.command("serve");
        cmd.arg("--db").arg(self.db()).arg("session-start");
        let out = run(cmd, None, Duration::from_secs(60))?;
        if !out.ok() {
            return Err(out.describe());
        }
        for needed in ["walk-through-the-answer-guard-once", "say-what-actually-happened", "owner-setup-answers", "first-session-questions"] {
            if !out.stdout.contains(needed) {
                return Err(format!("`serve session-start` never lists {needed}:\n{}", out.stdout));
            }
        }
        Ok(format!("{} characters, with the setup note and its defaults", out.stdout.len()))
    }

    /// The workflow starter pack reaches the hook: a `git commit` tool call
    /// is answered with the commit notes, before the commit runs.
    pub(crate) fn step_starter_pack_reaches_the_commit_hook(&self) -> StepResult {
        let settings = self.read_json(&self.settings())?;
        let parts = hook_parts(&settings["hooks"]["PreToolUse"][0]["hooks"][0]).ok_or("no PreToolUse command in settings.json")?;
        let mut cmd = Command::new(&parts[0]);
        cmd.args(&parts[1..]);
        let home = self.home();
        cmd.current_dir(self.elsewhere()).env("HOME", &home).in_home(&home);
        cmd.env("LOCALAPPDATA", home.join("localappdata")).env("XDG_DATA_HOME", home.join("xdg-data"));
        let payload = json!({
            "hook_event_name": "PreToolUse",
            "session_id": "release-smoke-commit",
            "cwd": self.elsewhere().display().to_string().replace('\\', "/"),
            "tool_name": "Bash",
            "tool_input": {"command": "git commit -m \"add greeting\""}
        })
        .to_string();
        let out = run(cmd, Some(&payload), Duration::from_secs(60))?;
        if !out.ok() {
            return Err(out.describe());
        }
        let parsed: Value =
            serde_json::from_str(out.stdout.trim()).map_err(|e| format!("hook output is not JSON ({e}): {}", out.stdout))?;
        let context = parsed["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or("");
        for needed in ["never-commit-a-secret", "commit-hygiene"] {
            if !context.contains(needed) {
                return Err(format!("a git commit was not answered with {needed}. It was answered with:\n{context}"));
            }
        }
        if parsed["hookSpecificOutput"]["permissionDecision"].as_str() == Some("deny") {
            return Err("the starter pack refused a plain git commit".to_string());
        }
        Ok("a git commit is answered with the starter commit notes and is not refused".to_string())
    }

    /// Run the SessionStart hook exactly as the settings.json line names it,
    /// against the new store, and expect the stored note back.
    pub(crate) fn step_session_start_serves_it(&self, token: &str) -> StepResult {
        let stdout = self.run_hook(
            "PreToolUse",
            &self.elsewhere(),
            json!({
                "hook_event_name": "PreToolUse",
                "session_id": "release-smoke-note",
                "cwd": self.elsewhere().display().to_string().replace('\\', "/"),
                "tool_name": "Bash",
                "tool_input": {"command": format!("{SMOKE_COMMAND} --run")}
            }),
        )?;
        let parsed: Value =
            serde_json::from_str(stdout.trim()).map_err(|e| format!("hook output is not JSON ({e}): {stdout}"))?;
        let context = parsed["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or("");
        if !context.contains(token) {
            return Err(format!("the PreToolUse hook did not bring the stored note back. It answered:\n{context}"));
        }
        Ok(format!("brought back {} characters, including the stored note", context.len()))
    }

    /// Run a hook event exactly as the settings.json line names it, from
    /// `cwd`, with `payload` on stdin. The raw stdout.
    pub(crate) fn run_hook(&self, event: &str, cwd: &Path, payload: Value) -> Result<String, String> {
        let settings = self.read_json(&self.settings())?;
        let parts = hook_parts(&settings["hooks"][event][0]["hooks"][0]).ok_or_else(|| format!("no {event} command in settings.json"))?;
        let mut cmd = Command::new(&parts[0]);
        cmd.args(&parts[1..]);
        let home = self.home();
        cmd.current_dir(cwd).env("HOME", &home).in_home(&home);
        cmd.env("LOCALAPPDATA", home.join("localappdata")).env("XDG_DATA_HOME", home.join("xdg-data"));
        let out = run(cmd, Some(&payload.to_string()), Duration::from_secs(60))?;
        if !out.ok() {
            return Err(out.describe());
        }
        Ok(out.stdout)
    }
}
