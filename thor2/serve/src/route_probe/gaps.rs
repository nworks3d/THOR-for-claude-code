use super::*;

/// The `revise` that adds `extra` to the rule, as a call text. A Path binding
/// the gate would refuse (the script's own place already holds a block's worth
/// of facts) is replaced by the Dir of its folder, and the text says so.
pub(crate) fn revise_for(store: &EventStore, item: &Item, id: &str, extra: &(TargetKind, String)) -> String {
    let call = |bindings: &[Binding]| {
        format!(
            "mcp__thor__revise(id: \"{id}\", {}, because: \"<this route reaches the same host, at least 20 characters>\")",
            model::store::binding_arguments(bindings)
        )
    };
    let with = |kind: TargetKind, value: &str| {
        let mut bindings = item.bindings.clone();
        bindings.push(Binding::Target { kind, value: value.to_string() });
        let mut updated = item.clone();
        updated.id = id.to_string();
        updated.bindings = bindings.clone();
        (bindings, updated)
    };
    let (bindings, updated) = with(extra.0, &extra.1);
    if extra.0 != TargetKind::Path || !gate_refuses(store, &updated) {
        return call(&bindings);
    }
    let flat = extra.1.replace('\\', "/");
    let Some((folder, _)) = flat.rsplit_once('/').filter(|(f, _)| !f.is_empty()) else {
        return format!("{} (the script's own place already holds {} facts, so the gate would refuse this)", call(&bindings), model::item::MAX_ITEMS);
    };
    let (dir_bindings, dir_updated) = with(TargetKind::Dir, folder);
    if gate_refuses(store, &dir_updated) {
        return format!(
            "no call is offered: the script's own place and its folder {folder} both already hold {} facts, so the gate would refuse either binding. Make room there first (fold, move or retract one of them)",
            model::item::MAX_ITEMS
        );
    }
    format!(
        "{} (the script's own place already holds {} facts and would refuse a binding, so this binds its folder {folder} instead)",
        call(&dir_bindings),
        model::item::MAX_ITEMS
    )
}

/// The rules of `store` with a route in `calls` that their bindings never
/// reach, most calls first. Pure: reads the store and the calls, changes
/// neither.
pub fn probe(store: &EventStore, calls: &[CallRow]) -> Vec<RouteGap> {
    probe_within(store, calls, None).0
}

/// What the probe found for one rule and host: how many calls, and the newest
/// one (its place in the calls and the script it ran).
pub(crate) struct Found {
    pub(crate) calls: usize,
    pub(crate) t: i64,
    pub(crate) at: usize,
    pub(crate) via_script: Option<String>,
    pub(crate) reach: Reach,
}

/// The gaps, most calls first, from what was found per (rule, host) place.
/// The example and the `revise` text are built here, once per gap, not for
/// every call.
pub(crate) fn gaps_of(store: &EventStore, rules: &Rules, calls: &[CallRow], found: BTreeMap<(usize, usize), Found>) -> Vec<RouteGap> {
    let mut out: Vec<RouteGap> = found
        .into_iter()
        .map(|((r, h), f)| {
            let (id, item, lits) = &rules[r];
            let row = &calls[f.at];
            let lit = &lits[h];
            let what = if lit.tool { "the tool" } else { "the host" };
            let bound_to = if lit.tool {
                let full = item
                    .bindings
                    .iter()
                    .find_map(|b| match b {
                        Binding::Target { kind: TargetKind::Command, value } if crate::script_routes::tool_suffix(value).as_deref() == Some(lit.text.as_str()) => {
                            value.split_whitespace().next().map(str::to_string)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| lit.text.clone());
                format!("the tool {full}")
            } else {
                format!("host {}", lit.text)
            };
            RouteGap {
                rule: id.clone(),
                host: lit.text.clone(),
                bound_to,
                reach: f.reach,
                calls: f.calls,
                example: match &f.via_script {
                    Some(script) => format!("{} (runs {script}, which names {what})", example_of(row)),
                    None => example_of(row),
                },
                revise: revise_for(store, item, id, &missing_binding(row, f.via_script.as_deref())),
            }
        })
        .collect();
    out.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.rule.cmp(&b.rule)).then_with(|| a.host.cmp(&b.host)));
    out
}

pub(crate) type Rules = Vec<(String, Item, Vec<Lit>)>;

/// The live rules that stand for at least one host or tool, with those.
pub(crate) fn rules_of(store: &EventStore) -> Rules {
    crate::live::live_items(store)
        .into_iter()
        .filter(|li| li.item.kind.can_fire())
        .map(|li| {
            let lits = hosts_of(&li.item);
            (li.id, li.item, lits)
        })
        .filter(|(_, _, lits)| !lits.is_empty())
        .collect()
}

/// Every host and tool word once, lowercase: what a call or a written file is
/// searched for.
pub(crate) fn needles_of(rules: &Rules) -> Vec<String> {
    let mut needles: Vec<String> = Vec::new();
    for (_, _, lits) in rules {
        for lit in lits {
            let needle = lit.text.to_lowercase();
            if !needles.contains(&needle) {
                needles.push(needle);
            }
        }
    }
    needles
}

/// A normalised path as the key of a script's content.
pub(crate) fn key_of(path: &Path) -> String {
    norm_path(&path.to_string_lossy())
}
