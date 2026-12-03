use super::*;

/// One line per rule of the reply rulebook or the capture rulebook beside the store that THOR
/// ignores (the guards drop such an entry and carry on, so nothing else says the rule does
/// nothing). Silent when every rule loads.
pub fn ignored_rules_lines(db: &Path) -> Vec<String> {
    serve::capture::ignored_rules(db).iter().map(serve::capture::IgnoredRule::line).collect()
}

/// One line for the short summary: how many rules are ignored and why, with the one next step.
/// `None` when every rule loads.
pub fn ignored_rules_summary(db: &Path) -> Option<String> {
    let ignored = serve::capture::ignored_rules(db);
    if ignored.is_empty() {
        return None;
    }
    let mut reasons: Vec<&str> = ignored.iter().map(|i| i.rule.reason).collect();
    reasons.sort_unstable();
    reasons.dedup();
    Some(format!(
        "{} rule(s) in the reply or capture rulebook beside your memory are ignored, because {}. They do nothing until they are fixed. Next step: ask your assistant to open the detailed report below, which names each rule and its file.",
        ignored.len(),
        reasons.join("; and because ")
    ))
}
