//! The powered acceptance measurement for Lane C's capture guard
//! (SPEC-ENFORCEMENT.md section 4): runs the two synthetic prompt sets
//! (`serve/eval/capture-eval-decisions.json`, at least 60 prompts that DO
//! state a durable decision, and `serve/eval/capture-eval-near-miss.json`,
//! at least 60 prompts that look like one but must not be flagged) through
//! the REAL matcher (`serve::capture::decide_capture`) against the REAL
//! shipped rulebook (`guard-capture-rulebook.example.json`), and reports
//! catch rate and false-block rate together, plus a per-class breakdown of
//! the near-miss set so a wrong class is visible, not averaged away.
//!
//! Pure text matching only - no store is opened at any point, so there is
//! nothing here that could touch the live store or a copy of it.
//!
//! Run (from the `thor2` workspace root):
//!   cargo run --release -p serve --example capture_eval            (the tuning sets)
//!   cargo run --release -p serve --example capture_eval -- fresh   (the fresh hold-out sets)
//!
//! The fresh sets are arrays of `{"id", "prompt", "class"}` objects, the tuning sets are plain
//! strings (decisions) and `{"text", "class"}` objects (near misses); both shapes are read.
//! Both JSON paths and the rulebook path can be overridden with CAPTURE_EVAL_DECISIONS /
//! CAPTURE_EVAL_NEAR_MISS / CAPTURE_EVAL_RULEBOOK.

use serde_json::Value;
use serve::capture;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn rulebook_path() -> PathBuf {
    std::env::var("CAPTURE_EVAL_RULEBOOK")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../guard-capture-rulebook.example.json")))
}

fn fresh() -> bool {
    std::env::args().nth(1).as_deref() == Some("fresh")
}

fn decisions_path() -> PathBuf {
    let file = if fresh() { "capture-eval-fresh-decisions.json" } else { "capture-eval-decisions.json" };
    std::env::var("CAPTURE_EVAL_DECISIONS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("eval").join(file))
}

fn near_miss_path() -> PathBuf {
    let file = if fresh() { "capture-eval-fresh-nearmiss.json" } else { "capture-eval-near-miss.json" };
    std::env::var("CAPTURE_EVAL_NEAR_MISS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("eval").join(file))
}

fn load_strings(path: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("could not read {}: {e}", path.display()));
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("could not parse {}: {e}", path.display()));
    v.as_array()
        .unwrap_or_else(|| panic!("{} is not a JSON array", path.display()))
        .iter()
        .map(|x| {
            x.as_str()
                .or_else(|| x.get("prompt").and_then(Value::as_str))
                .unwrap_or_else(|| panic!("entry is neither a string nor an object with a 'prompt' in {}", path.display()))
                .to_string()
        })
        .collect()
}

struct NearMiss {
    class: String,
    text: String,
}

fn load_near_miss(path: &std::path::Path) -> Vec<NearMiss> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("could not read {}: {e}", path.display()));
    let v: Value = serde_json::from_str(&text).unwrap_or_else(|e| panic!("could not parse {}: {e}", path.display()));
    v.as_array()
        .unwrap_or_else(|| panic!("{} is not a JSON array", path.display()))
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let class = x.get("class").and_then(Value::as_str);
            let text = x.get("text").or_else(|| x.get("prompt")).and_then(Value::as_str);
            match (class, text) {
                (Some(class), Some(text)) => NearMiss { class: class.to_string(), text: text.to_string() },
                _ => fail(&format!("entry {i} of {} has no 'class' and a 'text' or 'prompt' string", path.display())),
            }
        })
        .collect()
}

/// A measurement that cannot run says so and exits non-zero, so a script never reads an empty
/// input as a result.
fn fail(message: &str) -> ! {
    eprintln!("capture_eval: {message}");
    std::process::exit(1);
}

fn main() {
    let rulebook_path = rulebook_path();
    let rulebook_text = std::fs::read_to_string(&rulebook_path)
        .unwrap_or_else(|e| panic!("could not read rulebook at {}: {e}", rulebook_path.display()));
    let rule_count = capture::parse_rulebook(&rulebook_text).len();
    if rule_count == 0 {
        fail(&format!("the rulebook at {} holds no rules", rulebook_path.display()));
    }

    let decisions = load_strings(&decisions_path());
    let near_miss = load_near_miss(&near_miss_path());
    if decisions.is_empty() || near_miss.is_empty() {
        fail("a prompt set is empty, so no rate can be measured");
    }

    println!("Capture guard {} measurement (SPEC-ENFORCEMENT.md section 4)", if fresh() { "FRESH HOLD-OUT" } else { "acceptance" });
    println!("rulebook   : {} ({rule_count} rule(s))", rulebook_path.display());
    println!("decisions  : {} (n={})", decisions_path().display(), decisions.len());
    println!("near-miss  : {} (n={})", near_miss_path().display(), near_miss.len());
    println!();

    // --- catch rate --------------------------------------------------
    let mut caught_any_tier = 0usize;
    let mut caught_block_tier = 0usize;
    let mut missed: Vec<&str> = Vec::new();
    for prompt in &decisions {
        match capture::decide_capture(Some(&rulebook_text), prompt) {
            Some(d) => {
                caught_any_tier += 1;
                if d.tier == capture::Tier::Block {
                    caught_block_tier += 1;
                }
            }
            None => missed.push(prompt),
        }
    }
    let n_dec = decisions.len().max(1);
    println!(
        "catch rate (any tier)   : {caught_any_tier}/{} ({:.1}%)",
        decisions.len(),
        100.0 * caught_any_tier as f64 / n_dec as f64
    );
    println!(
        "catch rate (block tier) : {caught_block_tier}/{} ({:.1}%)",
        decisions.len(),
        100.0 * caught_block_tier as f64 / n_dec as f64
    );
    if !missed.is_empty() {
        println!("  missed (not flagged at all):");
        for m in &missed {
            println!("    - {m}");
        }
    }
    println!();

    // --- false-block rate (overall + per near-miss class) ------------
    let mut false_block_total = 0usize;
    let mut false_flag_any_tier_total = 0usize;
    let mut by_class: BTreeMap<String, (usize, usize)> = BTreeMap::new(); // class -> (false_block, total)
    let mut false_block_examples: Vec<(String, String, String)> = Vec::new();
    for nm in &near_miss {
        let entry = by_class.entry(nm.class.clone()).or_insert((0, 0));
        entry.1 += 1;
        match capture::decide_capture(Some(&rulebook_text), &nm.text) {
            Some(d) if d.tier == capture::Tier::Block => {
                false_block_total += 1;
                false_flag_any_tier_total += 1;
                entry.0 += 1;
                false_block_examples.push((nm.class.clone(), nm.text.clone(), d.rule_id.clone()));
            }
            Some(_) => {
                // warn tier: noise, not a turn-ending false BLOCK, but still
                // worth counting separately - see the "any tier" line below.
                false_flag_any_tier_total += 1;
            }
            None => {}
        }
    }
    let n_nm = near_miss.len().max(1);
    println!(
        "false-block rate (tier=block) : {false_block_total}/{} ({:.1}%)  <- the operationally meaningful number: this is what would have ended a turn",
        near_miss.len(),
        100.0 * false_block_total as f64 / n_nm as f64
    );
    println!(
        "false-flag rate (any tier)    : {false_flag_any_tier_total}/{} ({:.1}%)  <- includes warn-tier noise, never a block",
        near_miss.len(),
        100.0 * false_flag_any_tier_total as f64 / n_nm as f64
    );
    println!();
    println!("false-block rate by near-miss class:");
    for (class, (fb, total)) in &by_class {
        println!("  {class:<24} {fb}/{total} ({:.1}%)", 100.0 * *fb as f64 / *total as f64);
    }
    if !false_block_examples.is_empty() {
        println!();
        println!("false-blocked near-miss prompts:");
        for (class, text, rule_id) in &false_block_examples {
            println!("  [{class}] (rule: {rule_id}) {text}");
        }
    }
}
