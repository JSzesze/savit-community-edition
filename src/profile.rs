//! Savit Offline has its own application data and processing credentials.
use std::path::PathBuf;

pub(crate) const PROCESSING_KEY_SERVICE: &str = "Savit Offline Processing";

pub(crate) fn data_directory() -> Option<PathBuf> {
    std::env::var_os("SAVIT_OFFLINE_DATA_DIR").map(PathBuf::from).or_else(|| {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library/Application Support/Savit Offline"))
    })
}
