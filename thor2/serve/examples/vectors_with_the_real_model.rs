//! Checks that need the real per-user semantic model, which a unit test cannot
//! rely on being present: what `refresh` embeds, how its budget stops, and that
//! a refreshed sidecar holds the same rows as a rebuilt one.
//!
//!   cargo run -p serve --features semantic --example vectors_with_the_real_model
//!
//! Exits 0 when every check holds, 1 when one fails, 2 when the model is not on
//! this machine or the build has no `semantic` feature.

#[cfg(feature = "semantic")]
mod checks {
    use model::item::{Item, Kind};
    use serve::semantic_paths::{default_model_dir, model_present, DIM, MODEL_ID};
    use serve::vectors::{build, refresh, VectorStore};
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};
    use thor_core::event_store::EventStore;

    fn report(id: &str, text: &str) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Report,
            text: text.to_string(),
            bindings: vec![],
            severity: None,
            project: Some("example-project".to_string()),
            tags: vec![],
            expires: Some("2999-01-01".to_string()),
            key: None,
            falsifier: None,
            check: None,
        }
    }

    fn hash(text: &str) -> String {
        format!("{:x}", Sha256::digest(text.as_bytes()))
    }

    fn store_with(items: &[Item]) -> EventStore {
        let mut db = EventStore::in_memory().expect("in-memory store");
        for item in items {
            model::store::declare(&mut db, "s", "l", "a", item).expect("declare");
        }
        db
    }

    fn unit(slot: usize) -> Vec<f32> {
        let mut v = vec![0.0; DIM];
        v[slot % DIM] = 1.0;
        v
    }

    fn check(ok: bool, what: &str) -> Result<(), String> {
        if ok {
            println!("ok: {what}");
            Ok(())
        } else {
            Err(what.to_string())
        }
    }

    fn missing_stale_and_unchanged(model_dir: &Path) -> Result<(), String> {
        let db = store_with(&[
            report("missing", "the espresso machine needs descaling every month"),
            report("changed", "the bicycle tire needs replacing before winter"),
            report("unchanged", "the garden hose has a slow leak near the nozzle"),
        ]);
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("v.db");
        {
            let mut vs = VectorStore::open(&path).map_err(|e| e.to_string())?;
            vs.set_model_id(MODEL_ID).map_err(|e| e.to_string())?;
            let old = (
                "changed".to_string(),
                0usize,
                hash("the bicycle tire needs air before winter"),
                unit(1),
            );
            let same = ("unchanged".to_string(), 0usize, hash("the garden hose has a slow leak near the nozzle"), unit(2));
            vs.upsert_parts(&[old, same]).map_err(|e| e.to_string())?;
        }
        let outcome = refresh(&db, model_dir, &path, 0).map_err(|e| e.to_string())?;
        check(outcome.embedded == 2, "refresh embeds the missing and the changed item, never the unchanged one")?;
        check(outcome.deleted == 0 && outcome.remaining == 0 && !outcome.model_id_mismatch, "nothing deleted, nothing left over")?;
        let vs = VectorStore::open(&path).map_err(|e| e.to_string())?;
        let stored: std::collections::HashMap<String, String> = vs.all_ids_and_hashes().map_err(|e| e.to_string())?.into_iter().collect();
        check(stored.get("missing") == Some(&hash("the espresso machine needs descaling every month")), "the missing item has its hash")?;
        check(stored.get("changed") == Some(&hash("the bicycle tire needs replacing before winter")), "the changed item has its new hash")?;
        let kept = vs.get_many_best(&["unchanged".to_string()], &unit(2)).map_err(|e| e.to_string())?;
        check(kept.get("unchanged") == Some(&unit(2)), "the unchanged item's vector did not move at all")
    }

    fn the_budget_stops_at_n(model_dir: &Path) -> Result<(), String> {
        let db = store_with(&[
            report("a1", "the espresso machine needs descaling every month"),
            report("a2", "the bicycle tire needs replacing before winter"),
        ]);
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let path = dir.path().join("v.db");
        let outcome = refresh(&db, model_dir, &path, 1).map_err(|e| e.to_string())?;
        check(outcome.embedded == 1 && outcome.remaining == 1, "a budget of 1 embeds one item and leaves one")?;
        check(outcome.model_id_written, "the first write to a fresh sidecar stamps its model id")?;
        let vs = VectorStore::open(&path).map_err(|e| e.to_string())?;
        check(vs.all_ids_and_hashes().map_err(|e| e.to_string())?.len() == 1, "one item is stored")
    }

    fn refresh_and_build_store_the_same_rows(model_dir: &Path) -> Result<(), String> {
        let long = format!("{}\n\n{}\n\n{}", "first paragraph ".repeat(200), "second paragraph ".repeat(200), "third paragraph ".repeat(200));
        let db = store_with(&[report("short", "a short fact about the bbq recipe"), report("long", &long)]);
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let (built_path, refreshed_path) = (dir.path().join("built.db"), dir.path().join("refreshed.db"));
        check(build(&db, model_dir, &built_path).map_err(|e| e.to_string())? == 2, "build embeds both items")?;
        check(refresh(&db, model_dir, &refreshed_path, 0).map_err(|e| e.to_string())?.embedded == 2, "refresh embeds both items")?;
        let built = VectorStore::open(&built_path).map_err(|e| e.to_string())?;
        let refreshed = VectorStore::open(&refreshed_path).map_err(|e| e.to_string())?;
        let (mut a, mut b) = (built.all_ids_and_hashes().map_err(|e| e.to_string())?, refreshed.all_ids_and_hashes().map_err(|e| e.to_string())?);
        a.sort();
        b.sort();
        check(a == b, "both paths store the same ids with the same content hashes")?;
        // The best part of each id for several different queries is the same vector in both sidecars,
        // which holds only when every part is the same.
        let ids = ["short".to_string(), "long".to_string()];
        for slot in 0..16 {
            let query = unit(slot * 23);
            let x = built.get_many_best(&ids, &query).map_err(|e| e.to_string())?;
            let y = refreshed.get_many_best(&ids, &query).map_err(|e| e.to_string())?;
            check(x == y, &format!("query {slot}: build and refresh give bit-identical best parts"))?;
        }
        Ok(())
    }

    /// One named check of the example, run against the model folder.
    type Step = fn(&Path) -> Result<(), String>;

    pub fn run() -> i32 {
        let dir: Option<PathBuf> = default_model_dir().filter(|d| model_present(d));
        let Some(model_dir) = dir else {
            eprintln!("the semantic model is not on this machine: nothing was checked");
            return 2;
        };
        let steps: [(&str, Step); 3] = [
            ("missing, changed and unchanged items", missing_stale_and_unchanged),
            ("the budget", the_budget_stops_at_n),
            ("refresh and build agree", refresh_and_build_store_the_same_rows),
        ];
        let mut failed = false;
        for (name, step) in steps {
            println!("== {name}");
            if let Err(what) = step(&model_dir) {
                eprintln!("FAILED: {what}");
                failed = true;
            }
        }
        i32::from(failed)
    }
}

fn main() {
    #[cfg(feature = "semantic")]
    std::process::exit(checks::run());
    #[cfg(not(feature = "semantic"))]
    {
        eprintln!("this check needs the semantic feature: cargo run -p serve --features semantic --example vectors_with_the_real_model");
        std::process::exit(2);
    }
}
