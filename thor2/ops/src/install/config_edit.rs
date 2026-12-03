use super::*;

/// How often a change to a file another program also writes is redone on fresh content before it
/// is given up.
const MAX_EDIT_TRIES: usize = 5;

/// What an edit of a config file decided.
pub(crate) enum Edit<T> {
    /// The file is right as it is: nothing is written and nothing is backed up.
    Keep(T),
    /// The file becomes `text`; `value` is handed back to the caller once it is written.
    Write { text: String, value: T },
}

/// The file's text now, or `None` when there is no such file.
fn read_now(path: &Path) -> std::io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Change a config file that another program (Claude Code) may be writing at the same time.
/// There is no lock the other program honours, so this is optimistic: `edit` is given the text it
/// read (`None` for a missing file) and decides the new text; just before the file is replaced it
/// is read once more, and when it changed meanwhile `edit` is run again on the fresh text. After
/// `MAX_EDIT_TRIES` tries of a file that keeps changing the call fails and the file is left alone.
/// The first backup of the file as the person had it is made before the write (`backup_once`);
/// its path comes back with the value.
pub(crate) fn edit_config_file<T>(
    path: &Path,
    mut edit: impl FnMut(Option<&str>) -> anyhow::Result<Edit<T>>,
) -> anyhow::Result<(T, Option<PathBuf>)> {
    for _ in 0..MAX_EDIT_TRIES {
        let original = read_now(path)?;
        let (text, value) = match edit(original.as_deref())? {
            Edit::Keep(value) => return Ok((value, None)),
            Edit::Write { text, value } => (text, value),
        };
        let backup = original.as_deref().map(|raw| backup_once(path, raw)).transpose()?;
        if read_now(path)? == original {
            write_in_one_piece(path, text)?;
            return Ok((value, backup));
        }
    }
    anyhow::bail!(
        "{} keeps changing while THOR edits it (Claude Code may be writing it); nothing was changed. Close Claude Code and run the same command again",
        path.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_changes_between_the_read_and_the_write_is_edited_again_on_the_fresh_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude.json");
        fs::write(&path, "one").unwrap();
        let mut tries = 0;
        let (value, _) = edit_config_file(&path, |original| {
            tries += 1;
            if tries == 1 {
                // Claude Code writes its own change after we read, before we write.
                fs::write(&path, "one + theirs").unwrap();
            }
            let text = format!("{} + ours", original.unwrap());
            Ok(Edit::Write { text: text.clone(), value: text })
        })
        .unwrap();
        assert_eq!(tries, 2);
        assert_eq!(value, "one + theirs + ours");
        assert_eq!(fs::read_to_string(&path).unwrap(), "one + theirs + ours");
    }

    #[test]
    fn a_file_that_keeps_changing_fails_plainly_and_is_left_as_the_other_program_wrote_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude.json");
        fs::write(&path, "0").unwrap();
        let mut tries = 0;
        let said = edit_config_file(&path, |original| {
            tries += 1;
            fs::write(&path, format!("{tries}")).unwrap();
            Ok(Edit::Write { text: format!("{}x", original.unwrap()), value: () })
        })
        .unwrap_err()
        .to_string();
        assert_eq!(tries, MAX_EDIT_TRIES);
        assert!(said.contains("keeps changing") && said.contains("nothing was changed"), "{said}");
        assert_eq!(fs::read_to_string(&path).unwrap(), MAX_EDIT_TRIES.to_string());
    }

    #[test]
    fn a_missing_file_is_created_and_a_kept_file_is_not_touched_or_backed_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.json");
        let (_, backup) = edit_config_file(&path, |original| {
            assert!(original.is_none());
            Ok(Edit::Write { text: "{}".to_string(), value: () })
        })
        .unwrap();
        assert!(backup.is_none() && path.is_file());
        let (_, backup) = edit_config_file(&path, |_| Ok(Edit::Keep(()))).unwrap();
        assert!(backup.is_none() && !dir.path().join("new.json.bak").exists());
    }
}
