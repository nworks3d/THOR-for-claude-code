use super::*;

/// Every PreToolUse guard, in hook order, for one tool call - the three
/// values the hook resolves from the payload's working directory:
/// - `project`: the session's project (`project::session_project` - the
///   folder's own, else the one the session last worked in);
/// - `root`: the folder every check path resolves against, the top of the
///   checkout the session works in (`project::guard_root` - after a drift
///   into a folder of no project, the registered checkout of the project the
///   session kept);
/// - `cwd`: the session's working folder itself, which a RELATIVE path in a
///   call is relative to (`judged_path`).
pub fn pre_tool(
    store: &EventStore,
    tool_name: &str,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
    owner: Option<absent_guard::OwnerWords>,
) -> Judgement {
    pre_tool_in(&Live::of(store), tool_name, tool_input, project, root, cwd, owner)
}

/// `pre_tool` for a caller that judges many calls against one store (a replay
/// of real calls, `sweep`): the store's live items are read once into `live`
/// and shared, instead of once per call. The decision is the same function.
pub fn pre_tool_in(
    live: &Live,
    tool_name: &str,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
    owner: Option<absent_guard::OwnerWords>,
) -> Judgement {
    let mut judged = judged_in(live, tool_name, tool_input, project, root, cwd, owner);
    // A refusal that can yield to the owner's own request says how (`owner_asked`): every
    // rule it names is a rule of the memory that needs no go-word.
    if let Some(verdict) = judged.verdict.as_mut() {
        let rule_ids: Vec<String> = absent_guard::rule_ids_of(&verdict.reason).into_iter().map(str::to_string).collect();
        if crate::owner_asked::can_yield(live.store, &rule_ids) {
            verdict.reason = crate::owner_asked::with_hint(std::mem::take(&mut verdict.reason));
        }
    }
    judged
}

/// What a call is refused with while the memory cannot be read: the guard has no rules to judge
/// by, and a call let through "because no rule objects" would be the rules silently gone. It
/// names no rule, so the owner's own words cannot yield it (`owner_asked::can_yield`).
fn unreadable_memory_verdict(failure: &str, tool_name: &str) -> Verdict {
    Verdict {
        rule_id: None,
        target: tool_name.to_string(),
        repeat: None,
        reason: format!(
            "THOR could not read its memory ({failure}), so it cannot check this call against the rules and refuses it. Nothing was done. Nothing is needed from the person to retry: the call goes through again as soon as the memory can be read."
        ),
    }
}

pub(crate) fn judged_in(
    live: &Live,
    tool_name: &str,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
    owner: Option<absent_guard::OwnerWords>,
) -> Judgement {
    let mut judged = judged_by_rules(live, tool_name, tool_input, project, root, cwd, owner);
    if let Some(failure) = live.read_failure() {
        judged.verdict = Some(unreadable_memory_verdict(&failure, tool_name));
    }
    judged
}

fn judged_by_rules(
    live: &Live,
    tool_name: &str,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
    owner: Option<absent_guard::OwnerWords>,
) -> Judgement {
    let file_path = tool_input.and_then(|t| t.get("file_path")).and_then(|v| v.as_str());
    let mut judged = file_write_in(live, tool_name, file_path, tool_input, project, root, cwd);
    crate::trace::point("rules: the file write was judged");
    if judged.verdict.is_some() {
        return judged;
    }
    let call = Call::of(live, tool_name, tool_input, project, cwd);
    crate::trace::point("rules: the call was read");
    let by_command = command_in(live, tool_name, project, tool_input, call.as_ref(), root, cwd);
    crate::trace::point("rules: the command was judged");
    judged.pools.command = by_command.pools.command;
    if by_command.verdict.is_some() {
        judged.verdict = by_command.verdict;
        return judged;
    }
    judged.verdict = requires_in(live, tool_name, tool_input, call.as_ref(), project, owner);
    crate::trace::point("rules: what the call must carry was judged");
    judged
}

/// The file guard (see `absent_guard`'s module doc comment for the full
/// doctrine): a Write or Edit that carries content, judged LOCATION first,
/// then the content.
///
/// LOCATION FIRST, deliberately: it is the broader refusal (a file need not
/// carry any particular text to be refused, only to sit in the wrong place),
/// so when a write would trip both, the reason reported is the one that would
/// have refused it regardless of what it said. It is also the arm with the
/// least excuse for being silenced: the way out of it is not to satisfy the
/// rule, it is to write somewhere else.
///
/// The location pool is fetched separately from the content one:
/// `live::candidates_for` narrows by target KIND only, so a `Path`-only fetch
/// (what `ServeInput::add_file` builds) would never surface a `Dir`-bound
/// item. A `Path` AND a `Dir` placeholder target are added instead - the
/// value never matters for this narrowing, only the kind, and
/// `absent_guard::find_location_violation` alone decides real containment.
/// That pool never goes through `rank::select` (see `absent_guard`'s module
/// doc comment for why approximate matching is the wrong tool for a location
/// prohibition), and so carries no project scoping: a rule prohibiting writes
/// to a place is true or not whichever project the session resolves to.
///
/// The five arms, in order:
/// 1. location (`find_location_violation`);
/// 2. the ranked content pool (`find_violation`) - a path-anchored content
///    rule, the most specific statement about this file;
/// 3. content for a rule bound to a DIRECTORY (`find_dir_content_violation`):
///    `rank::select` drops such an item on a kind mismatch before it compares
///    a path, so it has to come from the kind-narrowed location pool;
/// 4. the self-contained form (`find_forbidden_violation`): a `Forbidden`
///    check has no anchor, so its Always binding carries its reach - every
///    write to every file. It needs no root but does need the session's
///    project, like the command arms: the literal carries no location, so
///    without it one project's forbidden text would refuse a write in every
///    other checkout (see `in_session_project`);
/// 5. the mirror image of all four (`find_missing_required`): not a literal
///    that must not appear, but one that must not disappear. Fed the file's
///    content AFTER the call (`absent_guard::content_after_write`), never the
///    fragment the call carries - a replacement fragment almost never
///    contains the required literal. A content it cannot resolve means this
///    arm simply does not run. Last, because an offending fragment someone
///    can see beats an absence they cannot.
///
/// A relative `file_path` names a file under the session's working folder
/// `cwd`, not under `root`; every arm judges the file it really names
/// (`judged_path`), and the refusal is filed under that same path.
///
/// Nothing to decide - no file path, a tool with no content, no matching
/// item, a stale anchor - is `verdict: None`, never a refusal: any error,
/// anywhere, is silence.
pub fn file_write(
    store: &EventStore,
    tool_name: &str,
    file_path: Option<&str>,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
) -> Judgement {
    file_write_in(&Live::of(store), tool_name, file_path, tool_input, project, root, cwd)
}

pub(crate) fn file_write_in(
    live: &Live,
    tool_name: &str,
    file_path: Option<&str>,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
) -> Judgement {
    let Some(file_path) = file_path else { return Judgement::default() };
    let Some(content) = absent_guard::proposed_content(tool_name, tool_input) else { return Judgement::default() };
    let content: &str = &content;
    let judged = judged_path(file_path, root, cwd);
    let file_path = judged.as_str();

    let mut location_input = ServeInput::default();
    location_input.add_target(TargetKind::Path, file_path);
    location_input.add_target(TargetKind::Dir, file_path);
    let location = live.candidates(&location_input);

    let mut input =
        ServeInput { project: project.map(str::to_string), root: root.map(Path::to_path_buf), ..Default::default() };
    input.add_file(file_path);
    let candidates = live.candidates(&input);
    let ranked = rank::select(&candidates, &input);

    let always = live.always_in(project);
    let reason = absent_guard::find_location_violation(&location, file_path, root)
        .or_else(|| absent_guard::find_violation(&ranked, file_path, content, root))
        .or_else(|| absent_guard::find_dir_content_violation(&location, file_path, content, root))
        .or_else(|| absent_guard::find_forbidden_violation(&always, content))
        .or_else(|| {
            absent_guard::content_after_write(tool_name, tool_input, root, file_path)
                .and_then(|after| absent_guard::find_missing_required(&location, file_path, &after, root))
        });

    // Per ATTEMPT, not per file (`absent_guard::attempt_key`): keying on the
    // file alone disarmed the guard for the rest of the session after one
    // refusal, so a second, different, genuinely forbidden write passed.
    let verdict = reason.map(|reason| {
        let attempt_text = absent_guard::attempt_text(tool_name, tool_input);
        Verdict {
            rule_id: absent_guard::rule_id_of(&reason).map(str::to_string),
            target: file_path.to_string(),
            repeat: Some(RepeatKey::File(absent_guard::attempt_key(file_path, attempt_text.as_deref()))),
            reason,
        }
    });
    // A replay feeds no staleness sidecar, so it copies no pool.
    let pools = match live.keeps_pools() {
        true => Pools {
            file: Some(FilePools { file_path: file_path.to_string(), location: owned(location), ranked }),
            command: None,
        },
        false => Pools::default(),
    };
    Judgement { verdict, pools }
}

/// The command guard (see `absent_guard`'s module doc comment, "THE COMMAND
/// guard"): a call carrying a "command" field (read the one way,
/// `absent_guard::proposed_command`, whatever the tool is called), cut into
/// its segments in the dialect of `tool_name` (see [`Call`]).
///
/// THE SHELL WRITE HOLE, checked FIRST. A rule anchored at a file with a
/// `contains` or `absent` check refuses an Edit/Write of that file, but `rm`,
/// `truncate -s 0`, `sed -i`, a `>`/`>>` redirect, `tee`, and a `mv`/`cp`
/// destination walked straight past it - a shell write is a write.
/// `input::shell_writes_in` reads those paths out of the SAME segments every
/// command tooth reads (a write on its own line, inside `$(...)` or inside a
/// `bash -lc` is found; one sent over `ssh` is not local), and each goes
/// through the location check and, only for a write that removes or empties
/// the file (where what remains is KNOWN to be nothing), the must-remain
/// check. A rewrite is never fed to the must-remain check: what a
/// `sed`/`tee`/redirect leaves behind cannot be known without running it, and
/// guessing risks a false refusal. A place out of bounds or a lost required
/// literal is a more specific complaint than a forbidden literal in the
/// command string, so it wins. A relative write target is relative to the
/// folder its segment runs in (`effective_dir`: the `cd` chain before it, or
/// its own `git -C`), and to the session's working folder `cwd` when the
/// segment names none or one no reader can resolve (`judged_path`): `rm
/// NOTES.md` from a subfolder removes the subfolder's file, never the one at
/// the top of the checkout. The refusal still quotes the path as the command
/// wrote it.
///
/// Then the command-anchored rules: a live Rule/Orientation bound to a
/// `Command` target whose check forbids a literal in the unit of a segment
/// its anchor reaches (`absent_guard::find_command_violation_in`). The files
/// and hosts the command NAMES are added as targets of their own, so a fact
/// anchored at a file reaches a shell command that reads it just as it
/// reaches a file tool - only the targets, never the moments a command
/// implies. EACH SEGMENT IS JUDGED UNDER ITS OWN PROJECT (`segment_projects`):
/// `cd ../other-checkout && git push` is judged by the other checkout's
/// rules when the store knows that project, a `cd` into a folder of no known
/// project - or one that did not take effect - keeps the session's, and a
/// global rule applies everywhere. The pool itself goes back to the hook
/// unscoped for the staleness sidecar.
///
/// The repeat key carries the command's own fingerprint beside the matched
/// anchor: the same command again is told it is a repeat, a different one
/// tripping the same rule gets its own plain wording, and neither gets
/// through.
pub fn command(
    store: &EventStore,
    tool_name: &str,
    tool_input: Option<&Value>,
    root: Option<&Path>,
    cwd: Option<&Path>,
    project: Option<&str>,
) -> Judgement {
    let live = Live::of(store);
    let call = Call::of(&live, tool_name, tool_input, project, cwd);
    command_in(&live, tool_name, project, tool_input, call.as_ref(), root, cwd)
}

/// A `forbidden` check on a TOOL, by its name (N14). A call with no `command`
/// (an MCP tool, `Agent`, `WebFetch`) is cut as the one pseudo-segment
/// `requires_in` already builds: the tool's name is its head and the
/// flattened input values are its unit. A rule whose Command anchor names
/// that tool reaches it, and its forbidden literals are looked for in those
/// values, or - for a whole-tool ban, a literal equal to the anchor - hit by
/// the reach itself. A call to ANY OTHER tool, or a shell command that only
/// mentions the name in its text, is not reached. A literal of the form
/// `key=value` addresses one top-level input field (`tool_call_fields`);
/// every other literal is looked for in the values.
pub(crate) fn tool_in(live: &Live, tool: &str, project: Option<&str>, tool_input: Option<&Value>, root: Option<&Path>) -> Judgement {
    let content = tool_input.map(tool_input_values).unwrap_or_default();
    let fields = tool_input.map(tool_call_fields).unwrap_or_default();
    let segments = [shell::tool_segment_with_fields(tool, &content, &fields)];
    let projects = [project.map(str::to_string)];
    let verdict = absent_guard::find_command_violation_in(live.checked(), &segments, Some(&projects), root).map(|(reason, anchor)| Verdict {
        rule_id: absent_guard::rule_id_of(&reason).map(str::to_string),
        target: tool.to_string(),
        repeat: Some(RepeatKey::Command(absent_guard::attempt_key(&anchor, Some(tool)))),
        reason,
    });
    Judgement { verdict, pools: Pools::default() }
}

pub(crate) fn command_in(
    live: &Live,
    tool_name: &str,
    project: Option<&str>,
    tool_input: Option<&Value>,
    call: Option<&Call>,
    root: Option<&Path>,
    cwd: Option<&Path>,
) -> Judgement {
    let (Some(command), Some(call)) = (absent_guard::proposed_command(tool_input), call) else {
        return if absent_guard::proposed_command(tool_input).is_none() {
            tool_in(live, tool_name, project, tool_input, root)
        } else {
            Judgement::default()
        };
    };

    for at in input::shell_writes_in(&call.segments) {
        let write = at.write;
        // A folder that is not there: the `cd` into it fails, and the write
        // lands where the command already was.
        let base = effective_dir(at.dir.as_deref(), cwd).filter(|dir| dir.is_dir());
        let path = judged_path(&write.path, root, base.as_deref().or(cwd));
        let mut location_input = ServeInput::default();
        location_input.add_target(TargetKind::Path, &path);
        location_input.add_target(TargetKind::Dir, &path);
        let location = live.candidates(&location_input);

        let shell_reason = absent_guard::find_location_violation(&location, &path, root).or_else(|| {
            matches!(write.effect, ShellWriteEffect::Removed | ShellWriteEffect::Emptied)
                .then(|| absent_guard::find_missing_required(&location, &path, "", root))
                .flatten()
        });
        let Some(shell_reason) = shell_reason else { continue };

        let verb = match write.effect {
            ShellWriteEffect::Removed => "removed",
            ShellWriteEffect::Emptied => "emptied",
            ShellWriteEffect::Rewritten => "rewritten",
        };
        return Judgement {
            verdict: Some(Verdict {
                rule_id: absent_guard::rule_id_of(&shell_reason).map(str::to_string),
                reason: format!(
                    "{shell_reason} The command `{command}` would have {verb} {}. Nothing was done.",
                    write.path
                ),
                target: command.to_string(),
                repeat: None,
            }),
            pools: Pools::default(),
        };
    }

    let mut targets = ServeInput::default();
    targets.add_target(TargetKind::Command, command);
    for path in input::paths_in_command(command) {
        targets.add_target(TargetKind::Path, &path);
    }
    for host in input::hosts_in_command(command) {
        targets.add_target(TargetKind::Host, &host);
    }
    let items = live.candidates(&targets);

    let verdict = absent_guard::find_command_violation_in(&items, &call.segments, Some(&call.projects), root).map(
        |(reason, anchor)| Verdict {
            rule_id: absent_guard::rule_id_of(&reason).map(str::to_string),
            target: command.to_string(),
            repeat: Some(RepeatKey::Command(absent_guard::attempt_key(&anchor, Some(command)))),
            reason,
        },
    );
    if !live.keeps_pools() {
        return Judgement { verdict, pools: Pools::default() };
    }
    let pool = CommandPool { command: command.to_string(), items: owned(items), segments: call.segments.clone() };
    Judgement { verdict, pools: Pools { file: None, command: Some(pool) } }
}

/// The conditional guard, and the only arm that catches an OMISSION: a live
/// Rule/Orientation reached through a `Command` target, carrying a
/// `Check::Requires`, refuses a call whose own input trips the trigger and
/// says none of the requirements.
///
/// WHAT IT READS. Every VALUE in `tool_input`, flattened to one string
/// (`tool_input_values`) - never the field names, so a rule cannot match the
/// shape of the payload instead of what the caller wrote. That makes it work
/// for any tool: a script, a prompt, a command, an argument list. The reach
/// is decided per segment of the real command when the call carries one
/// (see [`Call`]), and against the bare tool name otherwise - one
/// pseudo-segment whose unit is the flattened input (`shell::tool_segment`)
/// (`absent_guard::find_requires_violation_in`).
///
/// Every live item, not just the Always pool: a conditional rule about one
/// tool hangs on a Command target, and narrowing the pool first would drop
/// exactly those. EACH SEGMENT IS JUDGED UNDER ITS OWN PROJECT (
/// per segment since the door): a rule written for one checkout ("pip must
/// carry --no-deps" for one repository's own fork) refused an ordinary `pip
/// install` in an unrelated repository - a false block, the most expensive
/// thing this system can do. A call with no command runs in the session's
/// own project.
pub fn requires(
    store: &EventStore,
    tool: &str,
    tool_input: Option<&Value>,
    project: Option<&str>,
    cwd: Option<&Path>,
) -> Option<Verdict> {
    let live = Live::of(store);
    let call = Call::of(&live, tool, tool_input, project, cwd);
    requires_in(&live, tool, tool_input, call.as_ref(), project, None)
}

/// `owner`: where the live hook reads the owner's own words for a rule marked
/// owner-approval;
/// `None` in THOR's own trial, which builds the calls it tries.
pub(crate) fn requires_in(
    live: &Live,
    tool: &str,
    tool_input: Option<&Value>,
    call: Option<&Call>,
    project: Option<&str>,
    owner: Option<absent_guard::OwnerWords>,
) -> Option<Verdict> {
    let command = absent_guard::proposed_command(tool_input);
    let content = tool_input_values(tool_input?);
    if content.is_empty() {
        return None;
    }
    let candidates = live.checked();
    let reason = match call {
        Some(call) => absent_guard::find_requires_violation_owned(candidates, &call.segments, Some(&call.projects), &content, owner),
        None => {
            let fields = tool_input.map(tool_call_fields).unwrap_or_default();
            let mut segment = shell::tool_segment_with_fields(tool, &content, &fields);
            segment.input = tool_input.map(shell::input_fields).unwrap_or_default();
            let segments = [segment];
            let projects = [project.map(str::to_string)];
            absent_guard::find_requires_violation_owned(candidates, &segments, Some(&projects), &content, owner)
        }
    }?;
    Some(Verdict {
        rule_id: absent_guard::rule_id_of(&reason).map(str::to_string),
        target: command.unwrap_or(tool).to_string(),
        repeat: None,
        reason,
    })
}
