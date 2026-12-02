use super::*;

/// For every raw, the first and the last raw of its pipeline (the raws of one
/// pipeline always sit next to each other).
fn pipeline_bounds(raws: &[Raw]) -> (Vec<usize>, Vec<usize>) {
    let n = raws.len();
    let (mut first, mut last) = (vec![0; n], vec![0; n]);
    let mut k = 0;
    while k < n {
        let mut j = k;
        while j + 1 < n && raws[j + 1].pipeline == raws[k].pipeline {
            j += 1;
        }
        for i in k..=j {
            first[i] = k;
            last[i] = j;
        }
        k = j + 1;
    }
    (first, last)
}

/// For every raw, the byte offset where its line ends and the last raw that
/// starts before that (the raw itself at the least). Raws start in order, so
/// both are a binary search.
fn line_bounds(command: &str, raws: &[Raw]) -> Vec<(usize, usize)> {
    let newlines: Vec<usize> = command.match_indices('\n').map(|(at, _)| at).collect();
    raws.iter()
        .enumerate()
        .map(|(k, r)| {
            let line_end = newlines.get(newlines.partition_point(|&p| p < r.start)).copied().unwrap_or(command.len());
            let last = raws.partition_point(|x| x.start < line_end).saturating_sub(1).max(k);
            (line_end, last)
        })
        .collect()
}

/// `sums[k]` is the total `size` of raws `0..k`, so the size of any run of
/// raws is one subtraction.
fn prefix_sums(raws: &[Raw], size: impl Fn(&Raw) -> usize) -> Vec<usize> {
    let mut sums = Vec::with_capacity(raws.len() + 1);
    let mut total = 0;
    sums.push(0);
    for r in raws {
        total += size(r);
        sums.push(total);
    }
    sums
}

pub(crate) fn collect(command: &str, d: Dialect, depth: usize, start: Place, remote: bool, reading: &mut Reading) {
    let sh = d == Dialect::Sh;
    let (raws, too_deep) = Scanner::new(command, d).run();
    reading.overflow |= too_deep;
    let n = raws.len();
    let (first_of, last_of) = pipeline_bounds(&raws);
    let ends = compound_ends(&raws, d);
    let lines = line_bounds(command, &raws);
    let heredoc_bytes = prefix_sums(&raws, |r| if r.heredoc.is_empty() { 0 } else { r.heredoc.len() + 1 });
    let word_bytes = prefix_sums(&raws, |r| r.words.iter().map(|w| w.len() + 1).sum());
    let mut place = start;
    let mut groups = Groups::default();
    // Set by the first `cd` of the current and-or list that runs only on a
    // condition (after `&&` or `||`): where the folder was before it. When
    // the list ends the folder goes back there.
    let mut undo: Option<Undo> = None;
    // What the subshell or brace group the previous raw closed produced: the
    // output a redirect right after its `)` or `}` writes (`{ cat n; } > f`).
    let mut group_produced: Option<bool> = None;
    for k in 0..n {
        let raw = &raws[k];
        let prev = k.checked_sub(1).map(|p| raws[p].ended_by);
        match prev {
            // In PowerShell `( ... )` groups an expression in this very
            // scope: a `cd` in it holds after it.
            Some(Sep::Open) if sh => groups.push(GroupKind::Subshell, &place, &mut undo),
            Some(Sep::OpenBrace) => groups.push(GroupKind::Brace, &place, &mut undo),
            _ => {}
        }
        // After `||` a command runs only when the one before it failed, so a
        // conditional `cd` earlier in the list may not have run.
        if prev == Some(Sep::Or) {
            if let Some((dir, stack)) = &undo {
                place.dir = dir.clone();
                place.stack = stack.clone();
            }
        }
        let first_in_list =
            matches!(prev, None | Some(Sep::Semi | Sep::Newline | Sep::Background | Sep::Open | Sep::OpenBrace));
        let compound = (!raw.words.is_empty() && opens_compound(&raw.words, d)).then(|| ends[k].unwrap_or(lines[k].1));
        if let Some(j) = compound {
            groups.push(GroupKind::Compound(j), &place, &mut undo);
        }
        if !raw.words.is_empty() || !raw.redirects.is_empty() {
            let (first, last) = (first_of[k], last_of[k]);
            let (start, end, wf, wt) = match compound {
                Some(j) if ends[k].is_some() => (raw.start, raws[j].end, k, j),
                Some(j) => (raw.start, lines[k].0, k, j),
                None => (raws[first].start, raws[last].end, first, last),
            };
            let text = command.get(start..end.max(start)).unwrap_or("").trim();
            let cd_part = place.cd_text.trim();
            let size = text.len()
                + (heredoc_bytes[wt + 1] - heredoc_bytes[first])
                + if cd_part.is_empty() { 0 } else { cd_part.len() + 1 }
                + (word_bytes[wt + 1] - word_bytes[wf]);
            let own = command.get(raw.start..raw.end.max(raw.start)).unwrap_or("").trim().to_string();
            let in_budget = size <= reading.budget;
            let (unit, command_len, unit_words) = if in_budget {
                reading.budget -= size;
                let mut unit = text.to_string();
                let command_len = unit.len();
                for r in &raws[first..=wt] {
                    if !r.heredoc.is_empty() {
                        unit.push('\n');
                        unit.push_str(&r.heredoc);
                    }
                }
                if !cd_part.is_empty() {
                    unit.push('\n');
                    unit.push_str(cd_part);
                }
                let words = raws[wf..=wt].iter().flat_map(|r| r.words.iter().map(String::as_str)).collect::<Vec<_>>();
                (unit, command_len, words.join(" "))
            } else {
                // Over the budget: the segment's own text and heredoc only.
                // The flat reading added at the end holds the rest.
                reading.overflow = true;
                let mut unit = own.clone();
                let command_len = unit.len();
                if !raw.heredoc.is_empty() {
                    unit.push('\n');
                    unit.push_str(&raw.heredoc);
                }
                (unit, command_len, raw.words.join(" "))
            };
            let (head, program) = head_and_program(&raw.words, d, &own);
            let git_dir = if program == "git" || program == "git.exe" { git_dir_override(&raw.words) } else { None };
            let own_dir = match &git_dir {
                Some(g) => Some(join_dir(place.dir.as_deref(), g)),
                None => place.dir.clone(),
            };
            let own_any = match &git_dir {
                Some(_) if place.any_dir == place.dir => own_dir.clone(),
                Some(g) => Some(join_dir(place.any_dir.as_deref(), g)),
                None => place.any_dir.clone(),
            };
            let cd_before = place.cd_text.clone();
            let own_producer = raw.words.iter().any(|w| w != ":");
            if own_producer {
                groups.mark_produced();
            }
            let producer = own_producer || group_produced == Some(true);
            let redirects = raw
                .redirects
                .iter()
                .map(|(target, append)| Redirect { target: target.clone(), append: *append, producer })
                .collect();
            let masked = masked_reading(command, &raws, if in_budget { wf..=wt } else { k..=k }, d, &unit, command_len, k, &head);
            reading.out.push(Segment {
                words: raw.words.clone(),
                head: head.clone(),
                program,
                raw: own,
                unit,
                command_len,
                unit_words,
                fields: String::new(),
                input: Vec::new(),
                dir: own_dir.clone(),
                any_cd_dir: own_any.clone(),
                depth,
                remote,
                redirects,
                flat: false,
                tool: false,
                bounded: false,
                certain: first_in_list && groups.open.is_empty() && first == last && raw.ended_by != Sep::Background,
                masked,
            });
            // A `cd` moves the folder of what follows - when the shell does
            // not refuse it, and when it can take effect here at all: in sh a
            // pipeline of more than one command, and a command sent to the
            // background, each run in a subshell.
            let effect = cd_effect(&raw.words, &head, d);
            let own_subshell = raw.ended_by == Sep::Background || (sh && first != last);
            if !matches!(effect, CdEffect::None | CdEffect::Refused) && !own_subshell {
                if !first_in_list && undo.is_none() {
                    undo = Some((place.dir.clone(), place.stack.clone()));
                }
                place.apply(effect, command.get(raw.start..raw.end.max(raw.start)).unwrap_or(""));
            }
            let mut inner: Vec<(String, Dialect, bool)> = raw.subs.iter().map(|sub| (sub.clone(), d, false)).collect();
            inner.extend(wrapped_commands(&head, &raw.heredoc, d));
            if !inner.is_empty() && depth + 1 >= MAX_DEPTH {
                reading.overflow = true;
            } else {
                for (text, inner_d, to_remote) in inner {
                    // A wrapper's commands start where this one runs, the
                    // place its `cd` named included - never over ssh.
                    let start = if to_remote {
                        Place::default()
                    } else {
                        Place { dir: own_dir.clone(), any_dir: own_any.clone(), cd_text: cd_before.clone(), ..Place::default() }
                    };
                    collect(&text, inner_d, depth + 1, start, remote || to_remote, reading);
                }
            }
        }
        // What ends with this raw: a subshell or brace group, every loop or
        // if/case whose closer it is, and the and-or list.
        let closed = match raw.ended_by {
            Sep::Close if sh => groups.close(GroupKind::Subshell, &mut place, &mut undo),
            Sep::CloseBrace => groups.close(GroupKind::Brace, &mut place, &mut undo),
            _ => false,
        };
        // PowerShell does not track `( ... )`: what it closes is an expression.
        group_produced = if closed {
            Some(groups.closed_produced)
        } else {
            (!sh && raw.ended_by == Sep::Close).then_some(true)
        };
        while groups.close(GroupKind::Compound(k), &mut place, &mut undo) {}
        let list_ends = matches!(raw.ended_by, Sep::Semi | Sep::Newline | Sep::Background | Sep::End)
            || (matches!(raw.ended_by, Sep::Close | Sep::CloseBrace) && !closed);
        if list_ends {
            if let Some((dir, stack)) = undo.take() {
                place.dir = dir;
                place.stack = stack;
            }
        }
    }
}

pub(crate) const COMPOUND_OPENERS: &[&str] = &["while", "until", "for", "select", "if", "case"];
pub(crate) const PS_OPENERS: &[&str] = &["foreach", "do", "switch"];

fn closer_for(opener: &str) -> Option<&'static str> {
    match opener {
        "while" | "until" | "for" | "select" => Some("done"),
        "if" => Some("fi"),
        "case" => Some("esac"),
        _ => None,
    }
}

/// For every raw that opens a loop or if/case, the raw that closes it: the
/// matching `done`/`fi`/`esac` (nesting counted), or in PowerShell the `}`
/// that closes the first body brace. `None` when no closer is found, and the
/// caller then reads to the end of the line. One pass over the raws for all
/// of them, never one pass per opener: a line of ten thousand unclosed `if`s
/// must not cost a hundred million steps.
fn compound_ends(raws: &[Raw], d: Dialect) -> Vec<Option<usize>> {
    let n = raws.len();
    let mut ends = vec![None; n];
    if d == Dialect::PowerShell {
        // For a raw ended by `{`, the raw ended by the `}` that matches it.
        let mut matched = vec![None; n];
        let mut open = Vec::new();
        for (j, r) in raws.iter().enumerate() {
            match r.closed_by {
                Some('{') => open.push(j),
                Some('}') => {
                    if let Some(o) = open.pop() {
                        matched[o] = Some(j);
                    }
                }
                _ => {}
            }
        }
        // Read from raw k on: the first `{` opens the body and its match
        // closes it - unless a `}` comes first, which ends the unit at that
        // very `{`.
        let (mut next_open, mut next_close) = (None, None);
        for k in (0..n).rev() {
            match raws[k].closed_by {
                Some('{') => next_open = Some(k),
                Some('}') => next_close = Some(k),
                _ => {}
            }
            ends[k] = match next_open {
                Some(o) if next_close.is_some_and(|c| c < o) => Some(o),
                Some(o) => matched[o],
                None => None,
            };
        }
        return ends;
    }
    let mut open: Vec<(usize, &'static str)> = Vec::new();
    for (j, r) in raws.iter().enumerate() {
        let mut words = r.words.iter().map(String::as_str).peekable();
        while words.next_if(|w| matches!(*w, "do" | "then" | "else" | "elif" | "!" | "{")).is_some() {}
        let Some(w) = words.next() else { continue };
        if let Some(closer) = closer_for(w) {
            open.push((j, closer));
        } else if open.last().is_some_and(|&(_, closer)| closer == w) {
            if let Some((o, _)) = open.pop() {
                ends[o] = Some(j);
            }
        }
    }
    ends
}
