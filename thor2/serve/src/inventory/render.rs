use super::*;

pub fn render_text(inv: &Inventory) -> String {
    let mut out = String::new();
    let not_ordered = inv.folders.iter().filter(|f| !f.ordered && !f.nothing_to_move).count();
    out.push_str("Earlier Claude Code sessions on this computer (read-only look, nothing was changed)\n");
    out.push_str(&format!(
        "Sessions with something typed by the person: {}, listed: {} ({} left out: {} not in order, {} in order). Folders: {} ({} not in order yet).\n",
        inv.sessions_found,
        inv.sessions_found - inv.sessions_left_out,
        inv.sessions_left_out,
        inv.sessions_left_out_unordered,
        inv.sessions_left_out_ordered,
        inv.folders.len(),
        not_ordered
    ));
    if inv.folders.is_empty() {
        out.push_str("Nothing to order: no earlier sessions found.\n");
        return out;
    }
    if inv.nothing_to_order() {
        out.push_str(NOTHING_TO_ORDER_LINE);
        out.push('\n');
    }
    let file_line = |w: &WrittenFile| {
        format!("{}{} {}", if w.exists { "exists" } else { "gone  " }, if w.at_risk { " AT RISK" } else { "" }, w.path)
    };
    if inv.folders.iter().any(|f| f.without_folder) {
        out.push_str("\nCONVERSATIONS WITHOUT A FOLDER (the Claude desktop app runs these in a temporary scratch workspace it may clean up; files marked AT RISK sit there, so propose them first)\n");
        for f in inv.folders.iter().filter(|f| f.without_folder) {
            for s in &f.sessions {
                out.push_str(&format!("  session {}  {} .. {}  {} prompt(s)  [workspace {}]\n", s.session_id, s.first, s.last, s.prompts, f.folder));
                if f.nothing_to_move {
                    out.push_str("    NOTHING TO MOVE: this conversation left no file behind that still exists, so it does not stand in the way; you can still store what it taught\n");
                }
                out.push_str(&format!("    first prompt: {}\n", s.first_prompt));
                out.push_str(&format!("    transcript: {}\n", s.file));
                if !s.files.is_empty() {
                    out.push_str("    wrote:\n");
                    for w in &s.files {
                        out.push_str(&format!("      {}\n", file_line(w)));
                    }
                    if s.files_left_out > 0 {
                        out.push_str(&format!("      ... and {} more file(s) left out\n", s.files_left_out));
                    }
                }
            }
        }
    }
    for f in inv.folders.iter().filter(|f| !f.without_folder) {
        let state = match (&f.why_not_ordered, f.folder_exists) {
            (None, true) => "in order (a git repository or a THOR project)".to_string(),
            (None, false) => "in order, but the folder is gone".to_string(),
            (Some(w), true) => format!("NOT in order: {w}"),
            (Some(w), false) => format!("NOT in order: {w}; the folder is gone"),
        };
        out.push_str(&format!("\nFOLDER {}  [{}]\n", f.folder, state));
        for s in &f.sessions {
            out.push_str(&format!("  session {}  {} .. {}  {} prompt(s)\n", s.session_id, s.first, s.last, s.prompts));
            out.push_str(&format!("    first prompt: {}\n", s.first_prompt));
            out.push_str(&format!("    transcript: {}\n", s.file));
            if !s.files.is_empty() {
                out.push_str("    wrote:\n");
                for w in &s.files {
                    out.push_str(&format!("      {}\n", file_line(w)));
                }
                if s.files_left_out > 0 {
                    out.push_str(&format!("      ... and {} more file(s) left out\n", s.files_left_out));
                }
            }
        }
    }
    if inv.snapshot_unreadable {
        out.push_str("
THE LIST OF FILES THAT WERE LOOSE AT THE INSTALL CANNOT BE READ (loose-snapshot.json), so it is not known whether any of them is gone; the proposal and the person's answer are the way to settle the step
");
    }
    if !inv.vanished.is_empty() {
        out.push_str("\nNO LONGER THERE (these files were loose when THOR was installed, are gone now, and no tidy-up moved them; the proposal and the person's answer are still the way to settle the step)\n");
        for p in &inv.vanished {
            out.push_str(&format!("  gone   {p}\n"));
        }
    }
    if !inv.loose_files.is_empty() {
        out.push_str("\nLOOSE FILES that sessions wrote straight into the home folder, Desktop, Documents or Downloads\n");
        for w in &inv.loose_files {
            out.push_str(&format!("  {}\n", file_line(w)));
        }
        if inv.loose_files_left_out > 0 {
            out.push_str(&format!("  ... and {} more left out\n", inv.loose_files_left_out));
        }
    }
    out
}

// ------------------------------------------------------------------ digest

/// One session as plain text that is cheap to read: what the person typed,
/// the assistant's last reply to each prompt, and one line per tool call.
/// Never a secret, and cut at about `DIGEST_CHARS`.
pub fn digest(file: &Path) -> Result<String, String> {
    let content = std::fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let mut lines: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut cwd = String::new();
    let flush = |pending: &mut Option<String>, lines: &mut Vec<String>| {
        if let Some(r) = pending.take() {
            lines.push(format!("CLAUDE: {}", clip(&r, DIGEST_ITEM_CHARS)));
        }
    };
    for line in content.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if cwd.is_empty() {
            cwd = cwd_and_ts(&v).0.unwrap_or_default();
        }
        for event in events_of_line(&v) {
            match event {
                Event::Prompt { text, ts } => {
                    flush(&mut pending, &mut lines);
                    let day = ts.get(..10).unwrap_or("");
                    lines.push(format!("PERSON ({day}): {}", clip(&text, DIGEST_ITEM_CHARS)));
                }
                Event::Reply { text } => pending = Some(text),
                Event::Tool { name, detail, .. } => {
                    let d = clip(&detail, 120);
                    lines.push(if d.is_empty() { format!("  tool: {name}") } else { format!("  tool: {name} {d}") });
                }
            }
        }
    }
    flush(&mut pending, &mut lines);
    let mut out = format!("Session {} (folder {})\n", file.file_stem().and_then(|s| s.to_str()).unwrap_or(""), cwd);
    let total = lines.len();
    for (i, l) in lines.iter().enumerate() {
        if out.chars().count() + l.chars().count() > DIGEST_CHARS {
            out.push_str(&format!("... cut here: {} more line(s) left out\n", total - i));
            break;
        }
        out.push_str(l);
        out.push('\n');
    }
    Ok(out)
}
