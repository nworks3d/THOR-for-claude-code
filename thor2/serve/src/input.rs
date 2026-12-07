//! What was about to happen, in the shape `rank::select` needs: zero or more
//! detected moments, zero or more targets, and the raw context text the
//! closeness key is derived from. Every constructor here is the ONLY place a
//! caller (hook, check, why) turns a real command/path/target into this
//! shape, so all three channels build it identically.

use intent::Action;
use model::item::TargetKind;
use std::path::PathBuf;

pub use model::normalize::{hosts_in_command, paths_in_command};

// ------------------------------------------------------------- extreme input
//
// A hook runs on every tool call and every prompt. A very long working folder makes the walk up
// its parents slow, and a very long prompt costs seconds and gigabytes. Real input is far below
// these limits, so the hook cuts a working folder and a prompt that are beyond them before
// anything reads it, and carries on: it never fails or refuses because of the size alone. The
// text of a tool call is the exception: it is never cut, because a write that stands anywhere in
// it must still be seen.

mod clamp;
mod shell_writes;
pub use clamp::*;
pub use shell_writes::*;

#[derive(Debug, Clone, Default)]
pub struct ServeInput {
    pub moments: Vec<Action>,
    pub targets: Vec<(TargetKind, String)>,
    /// Raw text of what actually happened (command, file path, or both) -
    /// never anything an item declared about itself. Source of the closeness
    /// key in `rank::closeness`.
    pub context: String,
    /// Which project this session is standing in, resolved once by
    /// `project::resolve_project` and carried here so `rank::select` can apply
    /// the same scoping session start already applies. `None` means the
    /// project could not be resolved, and then only global items are served -
    /// see `project::applies_to` for why that is the safe direction.
    pub project: Option<String>,
    /// The verbatim string last handed to `add_command` - `targets`/`context`
    /// hold this same text derived and mixed with other signals, which is right
    /// for ranking but not for a caller that needs the command as written.
    pub command: Option<String>,
    /// The verbatim string last handed to `add_file`, for the same reason
    /// `command` above exists.
    pub file: Option<String>,
    /// The project ROOT this session is standing in - the same filesystem
    /// root `serve/src/bin/serve.rs` already resolves once per hook call and
    /// threads into `absent_guard`'s own `root: Option<&Path>` parameters,
    /// carried here too so `rank::select`'s own anchor matching
    /// (`absent_guard::scoped_target_matches`) can tell a touched file
    /// INSIDE this project from one outside it. `None` exactly when no root
    /// was resolved (or none was ever supplied, e.g. a hand-built input) -
    /// `scoped_target_matches` then falls back to the old, root-blind
    /// comparison rather than guessing. See that function's own doc comment
    /// for the defect this exists to close.
    pub root: Option<PathBuf>,
    /// Whether `command` is a real shell command (`add_command`), not the bare
    /// name of a tool offered the same way (`add_tool_name`): only a shell call
    /// can be read-only in the sense of `read_only::is_read_only_call` (a Grep
    /// TOOL call is a search that fires the rules anchored at
    /// the place it searches).
    pub shell_call: bool,
    /// The shell `command` is written for: PowerShell for a PowerShell tool
    /// call, sh otherwise. A backslash is an escape in sh and a path separator
    /// in PowerShell, so `rank::select` must read the call in the dialect it
    /// was typed in (`dialect_for`).
    pub dialect: crate::shell::Dialect,
    /// What the scripts this call runs name (`script_routes::look_through`).
    /// Read only by the serving path (matching, rendering, recording), never by
    /// a guard: a route is an inference, so it can inform and never refuse.
    /// Empty unless `add_script_routes` was called.
    pub routes: Vec<crate::script_routes::RouteTargets>,
    /// Every value the tool call's own input carries, flattened (the text a
    /// `requires` check reads). Set by the moment-of-action hook only: a rule
    /// whose check is `requires` is then served only when the call holds its
    /// trigger (`rank::select`). `None` everywhere else.
    pub call_content: Option<String>,
    /// Who the call is for, for a note bound to `<tool> <field>=<helper>`
    /// (`helper_recipient`). Empty unless the hook (`add_call_input`) or a probe
    /// (`assume_helper`) filled it.
    pub recipient: crate::helper_recipient::HelperRecipient,
}

impl ServeInput {
    /// Read the script files the shell call `command` runs and keep the hosts and
    /// tool-name words they hold. Called by the hook after the guard has
    /// decided, never by `add_command` (which `check`, `why` and the probes
    /// share and which must stay pure). Silent on anything it cannot read.
    pub fn add_script_routes(&mut self, tool: &str, command: &str, cwd: Option<&std::path::Path>) {
        self.routes = crate::script_routes::look_through(tool, command, cwd);
    }

    pub fn is_empty(&self) -> bool {
        self.moments.is_empty() && self.targets.is_empty()
    }

    fn push_context(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if !self.context.is_empty() {
            self.context.push(' ');
        }
        self.context.push_str(text);
    }

    /// A command about to run: derives moments via `intent::from_command`,
    /// treats the command text itself as a possible `Target::Command` doel,
    /// and - see `paths_in_command`/`hosts_in_command` - every file and host
    /// the command NAMES as a doel of its own.
    pub fn add_command(&mut self, command: &str) {
        self.add_command_text(command, true);
    }

    /// The bare name of a tool (`Agent`, `Grep`, `Artifact`), offered the way a
    /// command is so that an anchor naming the tool reaches its call. Not a
    /// shell command: it is never read as a read-only call.
    pub fn add_tool_name(&mut self, name: &str) {
        self.add_command_text(name, false);
    }

    fn add_command_text(&mut self, command: &str, shell: bool) {
        if command.is_empty() {
            return;
        }
        self.command = Some(command.to_string());
        self.shell_call = shell;
        let moments = intent::from_command(command).into_iter().map(|s| s.action);
        if shell && crate::read_only::is_read_only_call(&crate::shell::segments(command, crate::shell::Dialect::Sh)) {
            // The command text only MENTIONS the action (`grep "git push" docs`):
            // nothing is pushed, published or installed by a call that only looks.
            self.moments.extend(moments.filter(|a| !crate::read_only::CHANGES_THINGS.contains(a)));
        } else {
            self.moments.extend(moments);
        }
        self.targets.push((TargetKind::Command, command.to_string()));
        for path in paths_in_command(command) {
            self.targets.push((TargetKind::Path, path));
        }
        for host in hosts_in_command(command) {
            self.targets.push((TargetKind::Host, host));
        }
        self.push_context(command);
    }

    /// A file about to be read or written: derives moments via
    /// `intent::from_path` and treats the path itself as a `Target::Path` doel.
    pub fn add_file(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        self.file = Some(path.to_string());
        self.moments.extend(intent::from_path(path).into_iter().map(|s| s.action));
        self.targets.push((TargetKind::Path, path.to_string()));
        self.push_context(path);
    }

    /// The call's own input, whole: what a `requires` rule's trigger is looked for
    /// in (`call_content`). The moment-of-action hook calls it with the tool input.
    pub fn add_call_input(&mut self, tool_input: &serde_json::Value) {
        self.call_content = Some(crate::guard_verdict::tool_input_values(tool_input));
        self.recipient = crate::helper_recipient::HelperRecipient::of_call(tool_input);
    }

    /// The transcript of this session, where the helpers it started are found
    /// (read only when a note needs them). After `add_call_input`.
    pub fn add_transcript(&mut self, transcript: Option<PathBuf>) {
        self.recipient = std::mem::take(&mut self.recipient).with_transcript(transcript);
    }

    /// A probe that has no real call (doctor, a recorded verdict): it stands for a
    /// call to a helper, so a note bound to `<tool> <field>=<helper>` is a place
    /// of the tool.
    pub fn assume_helper(&mut self) {
        self.recipient = crate::helper_recipient::HelperRecipient::assumed();
    }

    /// An explicit target of any kind (symbol/route/host/project/...), for a
    /// human-driven `check`/`why` call that is not shaped like a real
    /// Claude Code hook payload.
    pub fn add_target(&mut self, kind: TargetKind, value: &str) {
        if value.is_empty() {
            return;
        }
        self.targets.push((kind, value.to_string()));
        self.push_context(value);
    }

    /// An explicit moment, named directly rather than derived from a command
    /// or path - lets a human ask "what fires on `publish`" without having to
    /// spell a command that would trigger it.
    pub fn add_moment(&mut self, action: Action) {
        if !self.moments.contains(&action) {
            self.moments.push(action);
        }
    }
}

#[cfg(test)]
mod extreme_input_tests;

#[cfg(test)]
mod tests;
