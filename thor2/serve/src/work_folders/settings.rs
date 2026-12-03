use super::*;

pub fn path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, FILE)
}

pub(crate) fn cache_path(db: &Path) -> PathBuf {
    thor_core::sidecar::beside(db, CACHE_FILE)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub temp_until_live: Option<PathBuf>,
    pub temp_max_age_days: i64,
    pub tools: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { temp_until_live: None, temp_max_age_days: DEFAULT_MAX_AGE_DAYS, tools: None }
    }
}

impl Settings {
    /// Nothing is named: every part of this module stays silent.
    pub fn is_empty(&self) -> bool {
        self.temp_until_live.is_none() && self.tools.is_none()
    }
}

/// The file as an object. A missing file is an empty one; a file that is not
/// JSON, or not an object, is an error (the hooks ignore it, `install` refuses
/// to overwrite what a person may have edited by hand).
pub(crate) fn read_object_strict(db: &Path) -> std::io::Result<Map<String, Value>> {
    let text = match std::fs::read_to_string(path(db)) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e),
    };
    let invalid = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("{} {why}", path(db).display()));
    match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(invalid("is not a JSON object")),
        Err(e) => Err(invalid(&format!("is not valid JSON ({e})"))),
    }
}

pub(crate) fn folder_from(object: &Map<String, Value>, key: &str) -> Option<PathBuf> {
    let text = object.get(key)?.as_str()?.trim();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

/// What the file names. Anything missing, malformed or out of range reads as
/// "not set".
pub fn settings(db: &Path) -> Settings {
    let object = read_object_strict(db).unwrap_or_default();
    let max_age = object.get("temp_max_age_days").and_then(Value::as_i64).filter(|days| *days > 0);
    Settings {
        temp_until_live: folder_from(&object, "temp_until_live"),
        temp_max_age_days: max_age.unwrap_or(DEFAULT_MAX_AGE_DAYS),
        tools: folder_from(&object, "tools"),
    }
}

/// Change the file under its lock, so two writers (`install` and a hand-run
/// setter) never lose each other's key. A malformed file stays an error: the
/// owner may have edited it by hand.
pub(crate) fn update(db: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> std::io::Result<()> {
    let file = path(db);
    let _lock = crate::store_dir::lock(&crate::store_dir::lock_path_of(&file));
    let mut object = read_object_strict(db)?;
    change(&mut object);
    let text = serde_json::to_string_pretty(&Value::Object(object)).unwrap_or_else(|_| "{}".to_string());
    crate::store_dir::write_durable(&file, format!("{text}\n"))
}

/// Name the temp-until-live folder, or take it away (`None`). Naming it also
/// writes the age limit into the file, so the knob is visible to somebody who
/// opens the file.
pub fn set_temp_folder(db: &Path, folder: Option<&str>) -> std::io::Result<()> {
    update(db, |object| match folder {
        Some(folder) => {
            object.insert("temp_until_live".to_string(), Value::from(folder));
            object.entry("temp_max_age_days").or_insert_with(|| Value::from(DEFAULT_MAX_AGE_DAYS));
        }
        None => {
            object.remove("temp_until_live");
        }
    })
}

/// Name the tools folder, or take it away (`None`).
pub fn set_tools_folder(db: &Path, folder: Option<&str>) -> std::io::Result<()> {
    update(db, |object| match folder {
        Some(folder) => {
            object.insert("tools".to_string(), Value::from(folder));
        }
        None => {
            object.remove("tools");
        }
    })
}

/// How long `check_folder` waits for a folder to answer.
pub(crate) const CHECK_LIMIT: Duration = Duration::from_secs(5);

/// A folder the owner names, checked before it is written down: it must be a
/// full path and an existing folder that answers. Returns the path to store
/// (trimmed, without surrounding quotes) or a plain sentence saying what to do.
pub fn check_folder(value: &str) -> Result<String, String> {
    let clean = value.trim().trim_matches('"').trim().to_string();
    if clean.is_empty() {
        return Err("no folder was given.".to_string());
    }
    let folder = PathBuf::from(&clean);
    if !folder.is_absolute() {
        let advice = if cfg!(windows) {
            r"Give the whole path, starting with a drive letter (for example C:\Work\tools) or, for a network folder, with two backslashes and the server name (\\server\share\tools)."
        } else {
            "Give the whole path, starting with a slash (for example /home/you/tools)."
        };
        return Err(format!("'{clean}' is not a full path. {advice}"));
    }
    let probe = folder.clone();
    match within(CHECK_LIMIT, move || probe.is_dir()) {
        Some(true) => Ok(clean),
        Some(false) => Err(format!(
            "there is no folder at {clean}. Check the spelling and, for a network folder, that the share is switched on and connected."
        )),
        None => Err(format!(
            "{clean} did not answer within {}. If it is a network folder, check that the share is switched on and connected, then run this again.",
            seconds(CHECK_LIMIT)
        )),
    }
}

// ------------------------------------------------------ the time limit

/// A read running on its own thread, waited for until a deadline.
pub struct Job<T> {
    rx: mpsc::Receiver<T>,
}

/// Start `work` on a worker thread. If no thread can be started the job simply
/// never answers, which reads as a timeout.
pub fn spawn<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Job<T> {
    let (tx, rx) = mpsc::channel();
    let _ = std::thread::Builder::new().name("work-folders".to_string()).spawn(move || {
        let _ = tx.send(work());
    });
    Job { rx }
}

impl<T> Job<T> {
    /// The answer, or `None` when it did not come by `deadline` (or the worker
    /// panicked).
    pub fn wait(self, deadline: Instant) -> Option<T> {
        self.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()
    }
}

/// `work`, if it finishes within `limit`.
pub fn within<T: Send + 'static>(limit: Duration, work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    spawn(work).wait(Instant::now() + limit)
}

// --------------------------------------------------------- reading text

/// The text of the first bytes of a file the way an editor wrote it: UTF-8
/// with or without a byte-order mark, or UTF-16 with one (what a PowerShell
/// redirect writes).
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |rest: &[u8], to_unit: fn([u8; 2]) -> u16| {
        // A trailing odd byte, from a read cut in the middle of a letter, is dropped.
        let units: Vec<u16> = rest.chunks(2).filter(|pair| pair.len() == 2).map(|pair| to_unit([pair[0], pair[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, u16::from_be_bytes);
    }
    String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').to_string()
}
