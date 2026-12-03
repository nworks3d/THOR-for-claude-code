use super::*;

// ------------------------------------ the record's two fences

/// The one module allowed to seal a new trial record: THOR's own trial.
const TRIAL_RECORD_BUILDERS: &[&str] = &["serve/src/teeth.rs", "serve/src/teeth/"];

/// `text` with its test modules blanked and its comment lines dropped: a
/// comment builds and reads nothing.
fn production_lines(text: &str) -> Vec<String> {
    without_test_modules(text)
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(str::to_string)
        .collect()
}

/// Whether `line` builds a trial record, or opens a way to: a struct
/// literal, `seal`, a trait impl for the type (a `From`, a `Default`), or
/// a rename the needles would miss.
fn builds_a_trial_record(line: &str) -> bool {
    let t = line.trim_start();
    let declares = t.starts_with("pub struct TrialRecord") || t.starts_with("impl TrialRecord");
    (!declares && line.contains("TrialRecord {"))
        || line.contains("TrialRecord::seal(")
        || line.contains("for TrialRecord")
        || line.contains("TrialRecord as ")
        || line.contains("= TrialRecord")
}

/// Every production file under `root` that builds a trial record outside
/// the allowed module. Test modules and `tests/` files are allowed: a
/// fixture needs a record.
fn trial_record_builders(root: &Path) -> Vec<String> {
    member_files(root)
        .into_iter()
        .filter(|(rel, _)| !rel.contains("/tests/") && !in_modules(rel, TRIAL_RECORD_BUILDERS))
        .filter(|(_, text)| production_lines(text).iter().any(|line| builds_a_trial_record(line)))
        .map(|(rel, _)| rel)
        .collect()
}

/// The functions of every inherent `impl TrialRecord` block under `root`,
/// each as `<file>: <fn>`. A new function there could build a record for
/// anyone, so the list is fixed.
fn trial_record_impl_fns(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, text) in member_files(root) {
        let lines = production_lines(&text);
        let mut inside = false;
        for line in &lines {
            if line.starts_with("impl TrialRecord") {
                inside = true;
                continue;
            }
            if inside && line == "}" {
                inside = false;
            }
            if inside {
                if let Some(rest) = line.trim_start().strip_prefix("pub fn ").or_else(|| line.trim_start().strip_prefix("fn ")) {
                    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    out.push(format!("{rel}: {name}"));
                }
            }
        }
    }
    out
}

#[test]
fn trial_record_is_built_only_in_teeth_rs() {
    let root = workspace_root();
    assert_every_member_has_sources(&root);
    assert_eq!(trial_record_builders(&root), Vec::<String>::new());
    assert_eq!(
        trial_record_impl_fns(&root),
        vec![
            "model/src/store/trial.rs: seal".to_string(),
            "model/src/store/trial.rs: fields".to_string(),
            "model/src/store/trial.rs: from_log".to_string(),
        ]
    );

    // Red: every way in, planted in a fixture tree; the allowed places
    // are not named.
    let tmp = tempfile::tempdir().unwrap();
    let plant = |rel: &str, text: &str| {
        let path = tmp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    plant("mcp/src/lib.rs", "fn f(fields: TrialFields) -> TrialRecord { TrialRecord { fields } }\n");
    plant("serve/src/bin/forge.rs", "fn f(x: TrialFields) { let r = model::store::TrialRecord::seal(x); }\n");
    // A trait impl with a where clause: only the `for TrialRecord` needle
    // sees its first line.
    plant(
        "ops/src/health.rs",
        "impl<T> From<T> for TrialRecord\nwhere\n    T: Into<TrialFields>,\n{\n    fn from(t: T) -> Self { todo!() }\n}\n",
    );
    plant("serve/src/rename.rs", "use model::store::TrialRecord as Box;\n");
    plant("serve/src/teeth.rs", "fn f(x: TrialFields) -> TrialRecord { TrialRecord::seal(x) }\n");
    plant("serve/tests/fixture.rs", "fn f(x: TrialFields) -> TrialRecord { TrialRecord::seal(x) }\n");
    plant(
        "serve/src/fixture_in_a_test_module.rs",
        "fn g() {}\n\n#[cfg(test)]\nmod tests {\n    fn f(x: TrialFields) { let _ = TrialRecord::seal(x); }\n}\n",
    );
    plant("serve/src/commented.rs", "// TrialRecord::seal(fields) is called in teeth.rs only\nfn g() {}\n");
    plant(
        "model/src/store.rs",
        "pub struct TrialRecord {\n    fields: TrialFields,\n}\n\nimpl TrialRecord {\n    pub fn seal(fields: TrialFields) -> Self {\n        Self { fields }\n    }\n\n    pub fn forge(fields: TrialFields) -> Self {\n        Self { fields }\n    }\n}\n",
    );
    assert_eq!(
        trial_record_builders(tmp.path()),
        vec![
            "mcp/src/lib.rs".to_string(),
            "ops/src/health.rs".to_string(),
            "serve/src/bin/forge.rs".to_string(),
            "serve/src/rename.rs".to_string(),
        ]
    );
    assert_eq!(
        trial_record_impl_fns(tmp.path()),
        vec!["model/src/store.rs: seal".to_string(), "model/src/store.rs: forge".to_string()]
    );
}

/// The functions of `model/src/store/trial.rs` allowed to touch the record's
/// key or read one back: its one writer and its one reader.
const TRIAL_RECORD_KEY_FNS: &[&str] = &["fn body_with_trial(", "fn trial_of(", "fn from_log("];

/// `lines` with the body of every function named in `fns` blanked, from
/// its signature to the closing brace at the signature's own indent.
fn without_fns(lines: Vec<String>, fns: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(lines.len());
    let mut closing: Option<String> = None;
    for line in lines {
        if let Some(end) = &closing {
            if &line == end {
                closing = None;
            }
            out.push(String::new());
            continue;
        }
        if fns.iter().any(|f| line.contains(f)) {
            let indent: String = line.chars().take_while(|c| *c == ' ').collect();
            closing = Some(format!("{indent}}}"));
            out.push(String::new());
            continue;
        }
        out.push(line);
    }
    out
}

/// Whether `line` reads a trial record back, or the key that holds one.
fn reads_a_trial_record(line: &str) -> bool {
    let names_the_type = line.contains("TrialRecord") || line.contains("TrialFields");
    let deserializes = ["from_str", "from_value", "from_slice", "from_reader", "deserialize"]
        .iter()
        .any(|d| line.contains(d));
    line.contains("teeth_trial") || line.contains("from_log(") || (names_the_type && deserializes)
}

/// Every production file under `root` that reads a trial record or its
/// key anywhere but `trial_of` (and the one writer of the key,
/// `body_with_trial`).
fn trial_record_readers(root: &Path) -> Vec<String> {
    member_files(root)
        .into_iter()
        .filter(|(rel, _)| !rel.contains("/tests/"))
        .filter_map(|(rel, text)| {
            let mut lines = production_lines(&text);
            if rel == "model/src/store/trial.rs" {
                lines = without_fns(lines, TRIAL_RECORD_KEY_FNS);
            }
            lines.iter().any(|line| reads_a_trial_record(line)).then_some(rel)
        })
        .collect()
}

#[test]
fn trial_record_is_deserialized_only_in_trial_of() {
    let root = workspace_root();
    assert_every_member_has_sources(&root);
    assert_eq!(trial_record_readers(&root), Vec::<String>::new());
    let store_rs = std::fs::read_to_string(root.join("model/src/store/trial.rs")).unwrap();
    let production = production_lines(&store_rs);
    for f in TRIAL_RECORD_KEY_FNS {
        assert_eq!(production.iter().filter(|l| l.contains(f)).count(), 1, "{f} is defined once in trial.rs");
    }

    // Red: every way in, planted in a fixture tree.
    let tmp = tempfile::tempdir().unwrap();
    let plant = |rel: &str, text: &str| {
        let path = tmp.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    plant("serve/src/lib.rs", "fn f(s: &str) { let _ = serde_json::from_str::<TrialRecord>(s); }\n");
    plant("ops/src/health.rs", "fn f(v: &serde_json::Value) -> bool { v.get(\"teeth_trial\").is_some() }\n");
    plant("mcp/src/lib.rs", "fn f(v: serde_json::Value) { let r: TrialFields = serde_json::from_value(v).unwrap(); }\n");
    plant("serve/src/body.rs", "#[derive(Deserialize)]\nstruct Body {\n    teeth_trial: TrialFields,\n}\n");
    plant("serve/tests/fixture.rs", "fn f(s: &str) { let _ = serde_json::from_str::<TrialFields>(s); }\n");
    plant(
        "model/src/store/trial.rs",
        "fn body_with_trial(body: &str) -> String {\n    format!(\"{body},\\\"teeth_trial\\\":1\")\n}\n\n\
         pub fn trial_of(v: &serde_json::Value) -> Option<TrialRecord> {\n    let raw = v.get(\"teeth_trial\")?;\n    \
         Some(TrialRecord::from_log(TrialFields::deserialize(raw).ok()?))\n}\n\n\
         pub fn side_door(v: &serde_json::Value) -> bool {\n    v.get(\"teeth_trial\").is_some()\n}\n",
    );
    assert_eq!(
        trial_record_readers(tmp.path()),
        vec![
            "mcp/src/lib.rs".to_string(),
            "model/src/store/trial.rs".to_string(),
            "ops/src/health.rs".to_string(),
            "serve/src/body.rs".to_string(),
            "serve/src/lib.rs".to_string(),
        ]
    );
}

/// STRIP-ON-CHANGE: a revise with no trial record that changes one field
/// of the fingerprint drops every `teeth:` label from the new body - one
/// case per field - and one that changes only tags, falsifier, expires or
/// key keeps it.
#[test]
fn a_revise_without_a_record_that_changes_the_fingerprint_drops_every_teeth_label() {
    type Change = Box<dyn Fn(&mut Item)>;
    let changes: Vec<(&str, Change)> = vec![
        ("kind", Box::new(|i: &mut Item| i.kind = Kind::Orientation)),
        ("text", Box::new(|i: &mut Item| i.text = "Never run `git push --force` on main, ever.".to_string())),
        ("bindings", Box::new(|i: &mut Item| i.bindings.push(Binding::Always))),
        ("check", Box::new(|i: &mut Item| i.check = Some(Check::Forbidden { literals: vec!["--force".to_string(), "push".to_string()] }))),
        ("project", Box::new(|i: &mut Item| i.project = Some("other".to_string()))),
        ("severity", Box::new(|i: &mut Item| i.severity = Some(Severity::Costly))),
    ];
    for (field, change) in changes {
        let mut store = EventStore::in_memory().unwrap();
        let mut item = force_push_rule(&format!("strip-{field}"));
        item.tags = vec![TEETH_WIRED_TAG.to_string(), "gotcha".to_string()];
        let record = sealed(&item, RecordedVerdict::RuleWired);
        declare_tried(&mut store, &item, &record);
        let mut updated = item.clone();
        change(&mut updated);
        revise(&mut store, "s", "l", "a", &item, &updated).unwrap_or_else(|e| panic!("{field}: {e}"));
        assert_eq!(head_tags(&store, &item.id), vec!["gotcha".to_string()], "{field}: the stale label is gone");
        assert!(matches!(current_verdict(&store, &item.id), CurrentVerdict::Undecided { .. }), "{field}");
    }
    let keeps: Vec<(&str, Change)> = vec![
        ("tags", Box::new(|i: &mut Item| i.tags.push("more".to_string()))),
        ("falsifier", Box::new(|i: &mut Item| i.falsifier = Some("A force push to main turns out harmless, twice.".to_string()))),
        ("key", Box::new(|i: &mut Item| i.key = Some("k".to_string()))),
    ];
    for (field, change) in keeps {
        let mut store = EventStore::in_memory().unwrap();
        let mut item = force_push_rule(&format!("keep-{field}"));
        item.tags = vec![TEETH_WIRED_TAG.to_string()];
        declare_tried(&mut store, &item, &sealed(&item, RecordedVerdict::RuleWired));
        let mut updated = item.clone();
        change(&mut updated);
        revise(&mut store, "s", "l", "a", &item, &updated).unwrap_or_else(|e| panic!("{field}: {e}"));
        assert!(head_tags(&store, &item.id).contains(&TEETH_WIRED_TAG.to_string()), "{field}: kept");
        assert_eq!(current_verdict(&store, &item.id), CurrentVerdict::RuleWired, "{field}");
    }
}

/// `WORKSPACE_MEMBERS` lists exactly the members the workspace manifest names, so a crate added
/// to the workspace is scanned by every grep test above.
#[test]
fn the_scanned_members_are_the_workspace_members() {
    let manifest = std::fs::read_to_string(workspace_root().join("Cargo.toml")).unwrap();
    let list = manifest.lines().find(|l| l.trim_start().starts_with("members")).expect("the manifest names its members");
    let named: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
    assert_eq!(named, WORKSPACE_MEMBERS.to_vec());
}

// ------------------------------------------ retired labels and needles

/// No write path emits the four retired labels any more: in production
/// code they are only ever read (compared), never pushed onto tags.
#[test]
fn no_write_path_emits_a_retired_teeth_label() {
    let root = workspace_root();
    let retired = [
        "TEETH_INFORMING_TAG",
        "TEETH_NOT_TRIED_TAG",
        "TEETH_REFUSES_LEGITIMATE_TAG",
        "TEETH_ANCHOR_COLLAPSED_TAG",
        "\"teeth:informing\"",
        "\"teeth:not-tried\"",
        "\"teeth:refuses-legitimate-use\"",
        "\"teeth:anchor-collapsed\"",
    ];
    let writes = [".push(", "vec![", ".insert(", ".extend(", "tags ="];
    let mut found = Vec::new();
    for (rel, text) in member_files(&root) {
        if rel.contains("/tests/") || rel.contains("/examples/") {
            continue;
        }
        for (n, line) in without_test_modules(&text).lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if retired.iter().any(|r| code.contains(r)) && writes.iter().any(|w| code.contains(w)) {
                found.push(format!("{rel}:{}", n + 1));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new(), "a retired label is written here");
}

/// No code reads the log's old `"check":{` needle (the tried-set that let
/// a reason count after a "real try"): a reason settles nothing now.
#[test]
fn no_code_reads_the_old_check_needle() {
    let root = workspace_root();
    let needles = ["\"\\\"check\\\":{\"", "ids_with_a_write_containing", "ids_whose_check_was_tried"];
    let mut found = Vec::new();
    for (rel, text) in member_files(&root) {
        if rel.contains("/tests/") || rel.contains("/examples/") {
            continue;
        }
        for (n, line) in without_test_modules(&text).lines().enumerate() {
            if needles.iter().any(|needle| line.contains(needle)) {
                found.push(format!("{rel}:{}", n + 1));
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
}
