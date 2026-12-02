//! Where the programs keep their memory inside a sandbox's home folder.

use crate::sandbox::Sandbox;
use std::path::PathBuf;

impl Sandbox {
    /// The memory file `install` creates under `LOCALAPPDATA`.
    pub fn db(&self) -> PathBuf {
        self.home().join("localappdata").join("thor2").join("thor.db")
    }
}
