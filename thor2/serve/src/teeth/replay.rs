//! Replaying a check over the real calls in the log.

use super::*;

// ------------------------------------------------------- the real calls

/// What the real calls in the log say about one command check.
#[derive(Debug, Default, Clone)]
pub(crate) struct Replay {
    /// Whole calls the anchor reaches.
    pub(crate) reached: usize,
    /// Cut calls the anchor reaches: the log recorded only part of them, so
    /// they were not tried.
    pub(crate) cut: usize,
    /// Whole calls the check would refuse.
    pub(crate) refused: Vec<RealCall>,
    /// Cut calls whose visible part carries a literal as a whole token.
    pub(crate) refused_cut: Vec<String>,
    /// Whole reached calls carrying a literal as a whole token.
    pub(crate) whole_hits: usize,
    /// For an inner requires trigger: reached calls whose raw text holds it,
    /// and those the matcher finds it in.
    pub(crate) trigger_raw: usize,
    pub(crate) trigger_found: usize,
}

impl Replay {
    pub(crate) fn line(&self) -> String {
        let examples: Vec<String> = self.refused.iter().take(3).map(|c| format!("'{}'", c.text)).collect();
        let mut line = format!("reaches {} whole real call(s) in the log; would refuse {}", self.reached, self.refused.len());
        if !examples.is_empty() {
            line.push_str(&format!(", e.g. {}", examples.join(", ")));
        }
        // Field test 5 (D2): a call the log recorded cut was NOT tried, so a
        // count of zero says nothing about it and is never read as safe.
        if self.cut > 0 {
            line.push_str(&format!(
                "; unknown: {} of {} reached call(s) not tried (the log kept only part of them, so 'would refuse {}' says nothing about them)",
                self.cut,
                self.reached + self.cut,
                self.refused.len()
            ));
            if !self.refused_cut.is_empty() {
                line.push_str(&format!("; {} of those carry the literal in the part that was kept", self.refused_cut.len()));
            }
        }
        line
    }

    /// K8(d): refuses more than half of at least 5 calls it can judge. A cut
    /// call counts only when the part that was kept already carries the
    /// literal (the hook would refuse it); a cut call that does not is
    /// unknown and counts neither way.
    pub(crate) fn majority(&self) -> bool {
        let judged = self.reached + self.refused_cut.len();
        let refused = self.refused.len() + self.refused_cut.len();
        judged >= 5 && refused * 2 > judged
    }

    /// Every call the check refuses, whole or cut: what a writer may name in
    /// `accept_refusing`.
    pub(crate) fn refused_texts(&self) -> Vec<String> {
        self.refused.iter().map(|c| c.text.clone()).chain(self.refused_cut.iter().cloned()).collect()
    }
}

/// How many refused calls a reply prints. One reply once listed every call and
/// ran to about 54,000 characters, which made an evaluation void.
const SHOWN_CALLS: usize = 5;

/// The first few calls a check would refuse, quoted, then how many more there
/// are. `accept_refusing` is still checked against the whole list, so a call
/// that is not shown here is accepted too.
pub(crate) fn shown_calls(listed: &[String]) -> String {
    let mut out = listed.iter().take(SHOWN_CALLS).map(|c| format!("'{c}'")).collect::<Vec<_>>().join(", ");
    if listed.len() > SHOWN_CALLS {
        out.push_str(&format!(
            " and {} more (not shown to keep this short; accept_refusing takes any call the check would refuse, shown or not)",
            listed.len() - SHOWN_CALLS
        ));
    }
    out
}

/// Replay a command check over the real calls its anchor reaches, through the
/// hook's own pipeline. A forbidden check can only refuse a call carrying one
/// of its literals, so a call without any is let through without running.
pub(crate) fn replay(item: &Item, corpus: &Corpus, root: &Path, known: &[String]) -> Option<Replay> {
    let anchor = command_anchor(&item.bindings)?;
    let check = item.check.as_ref()?;
    let literals: Vec<String> = match check {
        Check::Forbidden { literals } => literals.clone(),
        Check::Requires { .. } => Vec::new(),
        _ => return None,
    };
    let alone = Alone::of(item, known)?;
    let mut out = Replay::default();
    for call in corpus.reaching(anchor) {
        if item.project.as_deref().is_some_and(|project| corpus.made_elsewhere(call, project)) {
            continue;
        }
        if call.cut {
            out.cut += 1;
            if literals.iter().any(|l| call.hit(anchor, l)) {
                out.refused_cut.push(call.text.clone());
            }
            continue;
        }
        out.reached += 1;
        if literals.iter().any(|l| call.hit(anchor, l)) {
            out.whole_hits += 1;
        }
        if let Check::Requires { when, .. } = check {
            if !gate::requires_trigger_names_a_binding(when, &item.bindings) {
                let stem = shell::star_stem(when.trim()).unwrap_or(when.trim());
                if call.text.contains(stem) {
                    out.trigger_raw += 1;
                }
                if call.segments.iter().any(|s| shell::anchor_reaches(anchor, s) && shell::trigger_in_segment(s, when)) {
                    out.trigger_found += 1;
                }
            }
        }
        let may_refuse = matches!(check, Check::Requires { .. }) || literals.iter().any(|l| call.text.contains(l.as_str()));
        if may_refuse && alone.refuses(&bash(&call.text), root) {
            out.refused.push(call.clone());
        }
    }
    Some(out)
}
