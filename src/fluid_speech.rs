//! Explicit installation of the pinned Fluid Speech Pro Core ML models.
use crate::{Event, State, Tx, meeting::hex, meeting_capture::MeetingCapture, store::library_base};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::OnceLock,
    time::Duration,
};

const URL: &str = "https://huggingface.co/FluidVoice-Labs/fluid-speech-pro-coreml/resolve";
const CACHE_NAME: &str = "fluid-speech-pro";
const MARKER: &str = ".verified";
const FILE_ERROR: &str = "Couldn’t save Fluid Speech Pro. Check the available space on this Mac.";
const VERIFY_ERROR: &str = "A Fluid Speech Pro file failed verification. Try the download again.";
pub(crate) const DOWNLOAD_BYTES: u64 = 652_475_761;

#[derive(Default)]
pub(crate) struct Installation {
    pub busy: bool,
    pub downloading: bool,
    pub downloaded: u64,
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct Manifest {
    revision: String,
    files: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    path: String,
    size: u64,
    sha256: String,
}

fn manifest() -> &'static Manifest {
    static MANIFEST: OnceLock<Manifest> = OnceLock::new();
    MANIFEST.get_or_init(|| {
        serde_json::from_str(include_str!("../native/fluid-speech/model.json"))
            .expect("Fluid Speech Pro manifest must be valid")
    })
}

fn locations() -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let root = library_base()?.join("models");
    let slot = format!("{CACHE_NAME}-{}", manifest().revision);
    Ok((
        root.join(&slot),
        root.join(format!(".{slot}.partial")),
        root,
    ))
}

fn helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let directory = exe.parent()?;
    let path = directory.join("savit-fluid-speech");
    if path.is_file() {
        return Some(path);
    }
    #[cfg(test)]
    if directory.file_name().is_some_and(|name| name == "deps") {
        let path = directory.parent()?.join("savit-fluid-speech");
        return path.is_file().then_some(path);
    }
    None
}

pub(crate) fn macos_major() -> Option<u32> {
    static VERSION: OnceLock<Option<u32>> = OnceLock::new();
    *VERSION.get_or_init(|| {
        let mut version = [0u8; 32];
        let mut length = version.len();
        let status = unsafe {
            libc::sysctlbyname(
                c"kern.osproductversion".as_ptr(),
                version.as_mut_ptr().cast(),
                &mut length,
                std::ptr::null_mut(),
                0,
            )
        };
        (status == 0)
            .then(|| std::str::from_utf8(&version[..length.min(version.len())]).ok())
            .flatten()
            .and_then(|version| version.trim_end_matches('\0').split('.').next())
            .and_then(|major| major.parse::<u32>().ok())
    })
}

pub(crate) fn supported() -> bool {
    cfg!(target_arch = "aarch64")
        && macos_major().is_some_and(|major| major >= 15)
        && helper().is_some()
}

pub(crate) fn installed() -> bool {
    locations().is_ok_and(|(directory, _, _)| has_marker(&directory))
}

fn has_marker(directory: &Path) -> bool {
    !directory.is_symlink()
        && fs::symlink_metadata(directory.join(MARKER)).is_ok_and(|info| info.is_file())
}

fn valid_size(path: &Path, size: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_file() && info.len() == size)
}

pub(crate) fn transcriber(audio: &Path) -> Result<(File, MeetingCapture), String> {
    let (directory, _, root) = locations()?;
    if !has_marker(&directory) {
        return Err("Install Fluid Speech Pro in Settings → Meeting processing.".into());
    }
    // Don't race another Savit instance removing the model during an active
    // transcription. The caller keeps this lock alive until the helper exits.
    let lock = open_model_lock(&root)?;
    fs2::FileExt::try_lock_shared(&lock)
        .map_err(|_| "Fluid Speech Pro is being updated in another Savit window.")?;
    if !has_marker(&directory)
        || !manifest()
            .files
            .iter()
            .all(|asset| valid_size(&directory.join(&asset.path), asset.size))
    {
        return Err("Reinstall Fluid Speech Pro in Settings → Meeting processing.".into());
    }
    let directory = fs::canonicalize(directory)
        .map_err(|_| "Couldn’t open the Fluid Speech Pro model folder.")?;
    let mut helper =
        MeetingCapture::spawn_at(&helper().ok_or("Fluid Speech Pro is unavailable on this Mac.")?)?;
    helper.transcribe_fluid(audio, &directory)?;
    Ok((lock, helper))
}

fn private_directory(path: &Path) -> Result<(), String> {
    if path.is_symlink() {
        return Err(FILE_ERROR.into());
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(path)
        .map_err(|_| FILE_ERROR.into())
}

fn open_model_lock(root: &Path) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(root.join(".fluid-speech-pro.lock"))
        .map_err(|_| FILE_ERROR.into())
}

fn model_lock(root: &Path) -> Result<File, String> {
    let lock = open_model_lock(root)?;
    fs2::FileExt::try_lock_exclusive(&lock)
        .map_err(|_| "Fluid Speech Pro is in use by another Savit window.".to_owned())?;
    Ok(lock)
}

fn verify_file(file: &Path, asset: &Asset) -> bool {
    if !valid_size(file, asset.size) {
        return false;
    }
    let Ok(mut file) = File::open(file) else {
        return false;
    };
    let mut digest = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return hex(&digest.finalize()) == asset.sha256,
            Ok(length) => digest.update(&buffer[..length]),
            Err(_) => return false,
        }
    }
}

fn sync_dir(directory: &Path) -> Result<(), String> {
    File::open(directory)
        .and_then(|directory| directory.sync_all())
        .map_err(|_| FILE_ERROR.into())
}

fn install(active: impl Fn() -> bool, mut progress: impl FnMut(u64)) -> Result<(), String> {
    let (directory, staging, root) = locations()?;
    private_directory(&root)?;
    let _lock = model_lock(&root)?;
    if has_marker(&directory) {
        return Ok(());
    }
    private_directory(&staging)?;
    let pending = staging.join(".download");
    if fs::symlink_metadata(&pending).is_ok() {
        fs::remove_file(&pending).map_err(|_| FILE_ERROR)?;
    }
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(1_200))
        .build()
        .map_err(|_| "Couldn’t start the Fluid Speech Pro download.")?;
    let mut saved = 0;
    for asset in &manifest().files {
        if !active() {
            return Err("Fluid Speech Pro download paused.".into());
        }
        let file = staging.join(&asset.path);
        if !verify_file(&file, asset) {
            let parent = file.parent().ok_or(FILE_ERROR)?;
            private_directory(parent)?;
            let mut output = OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o600)
                .open(&pending)
                .map_err(|_| FILE_ERROR)?;
            let mut response = client
                .get(format!("{URL}/{}/{}", manifest().revision, asset.path))
                .send()
                .and_then(|response| response.error_for_status())
                .map_err(
                    |_| "Couldn’t download Fluid Speech Pro. Check your connection and try again.",
                )?;
            let mut digest = Sha256::new();
            let mut count = 0;
            let mut reported = saved;
            let mut buffer = [0; 64 * 1024];
            loop {
                if !active() {
                    return Err("Fluid Speech Pro download paused.".into());
                }
                let length = response.read(&mut buffer).map_err(
                    |_| "The Fluid Speech Pro download was interrupted. Try again to continue.",
                )?;
                if length == 0 {
                    break;
                }
                count += length as u64;
                if count > asset.size {
                    return Err(VERIFY_ERROR.into());
                }
                let data = &buffer[..length];
                digest.update(data);
                output.write_all(data).map_err(|_| FILE_ERROR)?;
                if saved + count - reported >= 4 * 1024 * 1024 {
                    reported = saved + count;
                    progress(reported);
                }
            }
            if count != asset.size || hex(&digest.finalize()) != asset.sha256 {
                return Err(VERIFY_ERROR.into());
            }
            output.sync_all().map_err(|_| FILE_ERROR)?;
            fs::rename(&pending, &file).map_err(|_| FILE_ERROR)?;
            sync_dir(parent)?;
        }
        saved += asset.size;
        progress(saved);
    }
    if !active() {
        return Err("Fluid Speech Pro download paused.".into());
    }
    crate::meeting::write_private(&staging.join(MARKER), manifest().revision.as_bytes())?;
    fs::rename(staging, directory).map_err(|_| FILE_ERROR)?;
    sync_dir(&root)
}

fn remove() -> Result<(), String> {
    let (directory, staging, root) = locations()?;
    let _lock = model_lock(&root)?;
    for path in [directory, staging] {
        match fs::remove_dir_all(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err("Couldn’t remove the Fluid Speech Pro download.".into()),
        }
    }
    sync_dir(&root)
}

impl State {
    pub(crate) fn change_fluid_speech(&mut self, download: bool, tx: &mut Tx) {
        if self.demo
            || !self.is_local_library()
            || !supported()
            || self.meeting_processing.fluid.busy
            || (!download && self.meeting_processing.job.is_some())
        {
            return;
        }
        self.meeting_processing.fluid = Installation {
            busy: true,
            downloading: download,
            ..Default::default()
        };
        let worker = self.worker();
        std::thread::spawn(move || {
            let result = if download {
                install(
                    || worker.active(),
                    |bytes| worker.send(Event::FluidSpeechProgress(bytes)),
                )
            } else if worker.active() {
                remove()
            } else {
                return;
            };
            worker.send(Event::FluidSpeechChanged(result));
        });
        tx.instant();
    }

    pub(crate) fn fluid_speech_changed(&mut self, result: Result<(), String>) {
        self.meeting_processing.fluid = Installation {
            error: result.err(),
            ..Default::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_manifest_has_only_relative_files_and_matches_the_download_size() {
        let manifest = manifest();
        assert_eq!(manifest.revision.len(), 40);
        assert_eq!(
            manifest.files.iter().map(|asset| asset.size).sum::<u64>(),
            DOWNLOAD_BYTES
        );
        let mut paths = std::collections::HashSet::new();
        for asset in &manifest.files {
            assert!(paths.insert(&asset.path));
            assert!(
                Path::new(&asset.path)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
            );
            assert!(
                asset.sha256.len() == 64
                    && asset.sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
            );
        }
    }

    #[test]
    #[ignore = "downloads the real model to an isolated SAVIT_OFFLINE_DATA_DIR"]
    fn user_download_publishes_the_verified_model() {
        assert!(std::env::var_os("SAVIT_OFFLINE_DATA_DIR").is_some());
        let (directory, staging, _) = locations().unwrap();
        assert!(!directory.exists());
        let library = tempfile::tempdir().unwrap();
        let mut state = State::default();
        let mut tx = Tx::default();
        state.open_local_library(crate::Cache::local_at(library.path().to_owned()));
        assert!(supported());
        state.change_fluid_speech(true, &mut tx);
        assert!(state.meeting_processing.fluid.busy);
        let started = std::time::Instant::now();
        let mut last = 0;
        while state.meeting_processing.fluid.busy && started.elapsed() < Duration::from_secs(300) {
            crate::poll(&mut state, started.elapsed().as_secs_f64(), &mut tx);
            last = last.max(state.meeting_processing.fluid.downloaded);
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(!state.meeting_processing.fluid.busy);
        assert!(
            state.meeting_processing.fluid.error.is_none(),
            "{:?}",
            state.meeting_processing.fluid.error
        );
        assert!(last > 0);
        assert!(installed());
        assert!(!staging.exists());
        assert!(
            manifest()
                .files
                .iter()
                .all(|asset| verify_file(&directory.join(&asset.path), asset))
        );
    }
}
