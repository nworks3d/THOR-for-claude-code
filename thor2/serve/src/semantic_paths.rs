//! Model/vector-sidecar identity and presence checks, deliberately kept free of the ONNX
//! embedding crate or any SQL dependency so this whole file compiles and runs in EVERY build,
//! feature or no feature. `status` and `doctor` must always be able to say which search mode is
//! active (a missing model is not an error but a silent fallback, and they say WHICH mode is
//! active so it is never unclear), and they must agree with each other and with
//! `lookup::search_best_effort` about what "the model" means: one definition, read by all three.
//!
//! `default_model_dir` resolves the per-user model directory (`LOCALAPPDATA` / `XDG_DATA_HOME` /
//! `HOME/.local/share`, then `thor/model`). The model files are a generic local
//! sentence-embedding model that is not owned by THOR. This crate only ever reads that
//! directory; it never writes, moves or deletes anything there.

use std::path::{Path, PathBuf};

/// The five files a "bring your own" ONNX embedding model needs, in the
/// exact names the embedder wrapper (feature `semantic`) reads. Kept here,
/// not in `embed.rs`, so presence can be checked without the feature.
pub const MODEL_FILES: [&str; 5] =
    ["model_optimized.onnx", "tokenizer.json", "config.json", "special_tokens_map.json", "tokenizer_config.json"];

/// Identity of the embedding model + pooling recipe this workspace's own vector sidecar was built
/// with. A sidecar stamped with another id holds vectors from another embedding space.
pub const MODEL_ID: &str = "paraphrase-multilingual-MiniLM-L12-v2@mean-thor2-v1";

/// Output dimensionality of the model above (`config.json`'s own
/// `hidden_size`, read directly off the installed model file - not assumed).
pub const DIM: usize = 384;

/// The per-user model directory: `LOCALAPPDATA`/`XDG_DATA_HOME`/
/// `HOME/.local/share`, then `thor/model`. `None`
/// when no per-user home resolves at all; callers treat that as "no model"
/// the same way a present-but-empty directory is treated.
pub fn default_model_dir() -> Option<PathBuf> {
    default_model_dir_from(|name| std::env::var(name).ok(), thor_core::app_data::local_app_data().as_deref())
}

/// `default_model_dir` over the environment variables `env` answers and the local app data
/// folder `app_data` (`None` off Windows).
fn default_model_dir_from(env: impl Fn(&str) -> Option<String>, app_data: Option<&Path>) -> Option<PathBuf> {
    let base = env("LOCALAPPDATA")
        .or_else(|| env("XDG_DATA_HOME"))
        .map(PathBuf::from)
        .or_else(|| env("HOME").map(|h| Path::new(&h).join(".local").join("share")))?;
    Some(model_dir_in(&base, app_data))
}

/// `<base>/thor/model`, or - for a program running outside the Claude desktop
/// app on Windows, where that folder only exists under the app's package
/// folder - the physical folder the app created. `app_data` is the per-user
/// local app data folder (`None` off Windows).
fn model_dir_in(base: &Path, app_data: Option<&Path>) -> PathBuf {
    let dir = base.join("thor").join("model");
    match app_data {
        Some(app_data) => thor_core::app_data::resolve_in(&dir, app_data),
        None => dir,
    }
}

/// True iff every file `MODEL_FILES` names is present in `dir` - a cheap
/// existence check, never a load, so a status line never pays the ~1.25s
/// ONNX session cost just to say whether the model is there.
pub fn model_present(dir: &Path) -> bool {
    MODEL_FILES.iter().all(|f| dir.join(f).is_file())
}

/// The vector sidecar's own path: `thor2-vectors.db` beside the main store.
pub fn default_vectors_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, "thor2-vectors.db")
}

/// Which mode `lookup::search_best_effort` is running in right now, in three
/// states - never fewer, because "compiled without the feature" and
/// "compiled in but the model is missing" both degrade to plain text match,
/// but for a different reason, and a person reading `status`/`doctor` should
/// never have to guess which one applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    /// The `semantic` feature was not compiled into this binary at all.
    CompiledOut,
    /// Compiled in, but no usable model was found at the resolved directory.
    ModelMissing,
    /// Compiled in and the model files are present (says nothing about
    /// whether any vectors have actually been built yet - see `vectors`'s
    /// own report for that).
    ModelPresent,
}

/// Resolve the active mode: `model_dir` overrides `default_model_dir` when
/// given (mirrors `serve vectors build --model-dir`'s own override).
pub fn search_mode(model_dir: Option<&Path>) -> SearchMode {
    if !cfg!(feature = "semantic") {
        return SearchMode::CompiledOut;
    }
    match model_dir.map(Path::to_path_buf).or_else(default_model_dir) {
        Some(dir) if model_present(&dir) => SearchMode::ModelPresent,
        _ => SearchMode::ModelMissing,
    }
}

/// One plain-language line stating the active mode - the exact text
/// `serve status` and `ops::health::semantic_line` (doctor) both print, so
/// the two can never phrase this differently.
pub fn mode_line(model_dir: Option<&Path>) -> String {
    match search_mode(model_dir) {
        SearchMode::CompiledOut => {
            "semantic search: not compiled into this binary (build with --features semantic to add meaning search)"
                .to_string()
        }
        SearchMode::ModelMissing => {
            let resolved = model_dir.map(Path::to_path_buf).or_else(default_model_dir);
            match resolved {
                Some(dir) => format!(
                    "semantic search: compiled in, but no model found at {} - falling back to plain text match",
                    dir.display()
                ),
                None => "semantic search: compiled in, but no per-user data directory could be resolved - falling back to plain text match".to_string(),
            }
        }
        SearchMode::ModelPresent => {
            let dir = model_dir.map(Path::to_path_buf).or_else(default_model_dir).expect("ModelPresent implies a resolved directory");
            format!("semantic search: model present at {} (see 'vectors-status' for how many are built)", dir.display())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_dir_falls_back_to_the_app_package_folder() {
        let local = tempfile::tempdir().unwrap();
        let physical = local.path().join("Packages").join("Claude_x").join("LocalCache").join("Local").join("thor").join("model");
        std::fs::create_dir_all(&physical).unwrap();
        assert_eq!(model_dir_in(local.path(), Some(local.path())), physical, "outside the app the physical folder is the model");
        assert_eq!(
            model_dir_in(local.path(), None),
            local.path().join("thor").join("model"),
            "off Windows nothing is looked up"
        );
        std::fs::create_dir_all(local.path().join("thor").join("model")).unwrap();
        assert_eq!(model_dir_in(local.path(), Some(local.path())), local.path().join("thor").join("model"));
    }

    #[test]
    fn the_default_model_dir_follows_the_per_user_data_folders_in_order() {
        let vars = |pairs: &'static [(&str, &str)]| {
            move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
        };
        let thor_model = |base: &str| Path::new(base).join("thor").join("model");
        let all = vars(&[("LOCALAPPDATA", "/local"), ("XDG_DATA_HOME", "/xdg"), ("HOME", "/home/me")]);
        assert_eq!(default_model_dir_from(all, None), Some(thor_model("/local")), "LOCALAPPDATA comes first");
        let xdg = vars(&[("XDG_DATA_HOME", "/xdg"), ("HOME", "/home/me")]);
        assert_eq!(default_model_dir_from(xdg, None), Some(thor_model("/xdg")));
        let home = vars(&[("HOME", "/home/me")]);
        assert_eq!(default_model_dir_from(home, None), Some(Path::new("/home/me").join(".local").join("share").join("thor").join("model")));
        assert_eq!(default_model_dir_from(vars(&[]), None), None, "no per-user data folder resolves at all");
    }

    #[test]
    fn model_present_is_false_on_an_empty_directory() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!model_present(dir.path()), "an empty directory must never read as a present model");
    }

    #[test]
    fn model_present_is_true_only_when_every_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        for (i, f) in MODEL_FILES.iter().enumerate() {
            assert!(!model_present(dir.path()), "must stay false until every file is present");
            std::fs::write(dir.path().join(f), format!("fixture {i}")).unwrap();
        }
        assert!(model_present(dir.path()), "must be true once all five files are present");
    }

    #[test]
    fn default_vectors_path_sits_next_to_the_store_under_its_own_name() {
        let db = Path::new("/some/where/thor2.db");
        let vectors = default_vectors_path(db);
        assert_eq!(vectors, Path::new("/some/where/thor2-vectors.db"));
    }

    // ------------------------------------------------------------ mode_line

    #[cfg(not(feature = "semantic"))]
    #[test]
    fn mode_line_says_not_compiled_when_the_feature_is_off() {
        // A default build still answers "which mode" plainly.
        let line = mode_line(None);
        assert!(line.contains("not compiled"), "{line}");
        assert_eq!(search_mode(None), SearchMode::CompiledOut);
    }

    #[cfg(feature = "semantic")]
    #[test]
    fn mode_line_says_missing_when_the_directory_has_no_model_files() {
        let dir = tempfile::tempdir().unwrap();
        let line = mode_line(Some(dir.path()));
        assert!(line.contains("no model found"), "{line}");
        assert!(line.contains("falling back"), "{line}");
        assert_eq!(search_mode(Some(dir.path())), SearchMode::ModelMissing);
    }

    #[cfg(feature = "semantic")]
    #[test]
    fn mode_line_says_present_when_every_model_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        for f in MODEL_FILES {
            std::fs::write(dir.path().join(f), "fixture").unwrap();
        }
        let line = mode_line(Some(dir.path()));
        assert!(line.contains("model present"), "{line}");
        assert_eq!(search_mode(Some(dir.path())), SearchMode::ModelPresent);
    }
}
