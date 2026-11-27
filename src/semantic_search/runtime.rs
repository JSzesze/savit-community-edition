use super::{DIMENSIONS, Vector};
use sha2::{Digest, Sha256};
use std::os::fd::AsRawFd;
use std::{
    fs::{self, File, OpenOptions},
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Mutex, OnceLock},
    time::Duration,
};

const MODEL: &str = "embeddinggemma-2-740m.litertlm";
const MODEL_SIZE: u64 = 484_622_336;
const MODEL_SHA: &str = "e7a8a2204b91e0f96e92960e84a09a89212e1633dcb7575a9bf3378b4df77f4c";
const MODEL_URL: &str = concat!(
    "https://huggingface.co/litert-community/embeddinggemma-2-740m-litert-lm/resolve/",
    "66011bd4f00a8b36a1d3c4ae7bf908b4891b4881/embeddinggemma-2-740m.litertlm"
);
static WORKER: Mutex<Option<Runtime>> = Mutex::new(None);

fn helper() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let directory = exe.parent()?;
    let helper = directory.join("savit-semantic-embedder");
    #[cfg(test)]
    if !helper.is_file() && directory.file_name().is_some_and(|name| name == "deps") {
        let helper = directory.parent()?.join("savit-semantic-embedder");
        return helper.is_file().then_some(helper);
    }
    helper.is_file().then_some(helper)
}

fn model_dir() -> Option<PathBuf> {
    let root = crate::profile::data_directory()?;
    Some(root.join("models/embeddinggemma-2-66011bd4"))
}

pub(super) fn available() -> bool {
    static SUPPORTED_OS: OnceLock<bool> = OnceLock::new();
    cfg!(target_arch = "aarch64")
        && *SUPPORTED_OS.get_or_init(|| {
            let mut version = [0u8; 32];
            let mut length = version.len();
            let result = unsafe {
                libc::sysctlbyname(
                    c"kern.osproductversion".as_ptr(),
                    version.as_mut_ptr().cast(),
                    &mut length,
                    std::ptr::null_mut(),
                    0,
                )
            };
            result == 0
                && std::str::from_utf8(&version[..length.min(version.len())])
                    .ok()
                    .and_then(|value| value.split('.').next())
                    .and_then(|major| major.trim_end_matches('\0').parse::<u32>().ok())
                    .is_some_and(|major| major >= 14)
        })
        && helper().is_some()
}

fn ready(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|info| info.is_file() && info.len() == MODEL_SIZE)
}

pub(super) fn can_query() -> bool {
    available() && model_dir().is_some_and(|dir| ready(&dir.join(MODEL)))
}

pub(super) fn prepare(active: &impl Fn() -> bool) -> Result<(), String> {
    let dir = model_dir().ok_or("Missing model cache directory")?;
    let model = dir.join(MODEL);
    if ready(&model) {
        return Ok(());
    }
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir_all(&dir).map_err(io)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".download.lock"))
        .map_err(io)?;
    fs2::FileExt::try_lock_exclusive(&lock).map_err(io)?;
    if ready(&model) {
        return Ok(());
    }
    let mut downloaded = tempfile::NamedTempFile::new_in(&dir).map_err(io)?;
    let mut response = reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| e.to_string())?
        .get(MODEL_URL)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let mut count = 0;
    let mut hash = Sha256::new();
    let mut bytes = [0; 64 * 1024];
    loop {
        if !active() {
            return Err("Model download interrupted".into());
        }
        let length = response.read(&mut bytes).map_err(io)?;
        if length == 0 {
            break;
        }
        count += length as u64;
        if count > MODEL_SIZE {
            return Err("Unexpected embedding model size".into());
        }
        hash.update(&bytes[..length]);
        downloaded.write_all(&bytes[..length]).map_err(io)?;
    }
    if count != MODEL_SIZE
        || hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            != MODEL_SHA
    {
        return Err("Unexpected embedding model checksum".into());
    }
    downloaded.as_file().sync_all().map_err(io)?;
    downloaded.persist(&model).map_err(|e| e.to_string())?;
    File::open(dir)
        .and_then(|directory| directory.sync_all())
        .map_err(io)
}

pub(super) fn embed(text: &str, active: &impl Fn() -> bool) -> Option<Vector> {
    let mut slot = WORKER.lock().ok()?;
    if !active() || text.is_empty() || text.len() > 16_384 {
        return None;
    }
    if slot.is_none() {
        *slot = Runtime::start();
    }
    let vector = slot.as_mut()?.embed(text);
    if vector.is_err() {
        *slot = None;
    }
    vector.ok().flatten().filter(|_| active())
}

struct Runtime {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Runtime {
    fn start() -> Option<Self> {
        let directory = model_dir()?;
        let model = directory.join(MODEL);
        if !ready(&model) {
            return None;
        }
        let cache = directory.join("compiled");
        fs::create_dir_all(&cache).ok()?;
        let mut child = Command::new(helper()?)
            .arg(model)
            .arg(cache)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        Some(Self {
            input: child.stdin.take()?,
            output: BufReader::new(child.stdout.take()?),
            child,
        })
    }
    fn embed(&mut self, text: &str) -> std::io::Result<Option<Vector>> {
        self.input.write_all(&(text.len() as u32).to_le_bytes())?;
        self.input.write_all(text.as_bytes())?;
        let mut request = libc::pollfd {
            fd: self.output.get_ref().as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // A wedged GPU helper should never own the query lane indefinitely.
        let result = unsafe { libc::poll(&mut request, 1, 20_000) };
        if result == 0 {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        if result < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut status = [0];
        self.output.read_exact(&mut status)?;
        if status[0] != 1 {
            return Ok(None);
        }
        let mut bytes = [0; DIMENSIONS * 4];
        self.output.read_exact(&mut bytes)?;
        let mut vector = [0.0; DIMENSIONS];
        for (dest, source) in vector.iter_mut().zip(bytes.chunks_exact(4)) {
            *dest = f32::from_le_bytes(source.try_into().expect("four bytes"));
        }
        let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        if !norm.is_finite() || norm <= 0.0 {
            return Ok(None);
        }
        for v in &mut vector {
            *v /= norm;
        }
        Ok(Some(vector))
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
