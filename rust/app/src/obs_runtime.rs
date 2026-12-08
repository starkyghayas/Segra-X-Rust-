use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

type Startup = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void) -> bool;
type Shutdown = unsafe extern "C" fn();
type IsInitialized = unsafe extern "C" fn() -> bool;
type GetVersion = unsafe extern "C" fn() -> *const c_char;
type AddModulePath = unsafe extern "C" fn(*const c_char, *const c_char);
type AddDataPath = unsafe extern "C" fn(*const c_char);
type LoadAllModules = unsafe extern "C" fn();

// Segra's pinned archive is built from the OBS 32.2.2 ABI and reports a
// product-specific suffix. Accept only that exact compatibility label or the
// upstream label; a changed minor/major version still needs an ABI review.
const SUPPORTED_OBS_VERSIONS: [&str; 2] = ["32.2.2", "32.2.2-segra"];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ObsRuntimeStatus {
    #[default]
    NotStarted,
    Starting,
    Initialized {
        version: String,
    },
    Failed(String),
    Stopped,
}

impl ObsRuntimeStatus {
    pub fn message(&self) -> String {
        match self {
            Self::NotStarted => "OBS runtime has not been started".to_owned(),
            Self::Starting => "Loading OBS runtime…".to_owned(),
            Self::Initialized { version } => {
                format!("OBS {version} loaded; capture graph setup is still pending")
            }
            Self::Failed(error) => format!("OBS is unavailable: {error}"),
            Self::Stopped => "OBS runtime stopped".to_owned(),
        }
    }

    pub fn is_initialized(&self) -> bool {
        matches!(self, Self::Initialized { .. })
    }
}

enum Command {
    Initialize,
    Shutdown,
}

/// Owns libobs on one worker thread. libobs has process-global state, so its startup,
/// module loading, and shutdown calls stay serialized and the dynamic library remains
/// loaded for the entire lifetime of the initialized runtime.
pub struct ObsRuntimeService {
    sender: Sender<Command>,
    status: Arc<Mutex<ObsRuntimeStatus>>,
    worker: Option<JoinHandle<()>>,
}

impl Default for ObsRuntimeService {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        let status = Arc::new(Mutex::new(ObsRuntimeStatus::NotStarted));
        let worker_status = Arc::clone(&status);
        let worker = thread::Builder::new()
            .name("segra-obs-runtime".to_owned())
            .spawn(move || {
                let mut runtime: Option<ObsRuntime> = None;
                while let Ok(command) = receiver.recv() {
                    match command {
                        Command::Initialize if runtime.is_none() => {
                            set_status(&worker_status, ObsRuntimeStatus::Starting);
                            match ObsRuntime::initialize() {
                                Ok(initialized) => {
                                    set_status(
                                        &worker_status,
                                        ObsRuntimeStatus::Initialized {
                                            version: initialized.version.clone(),
                                        },
                                    );
                                    runtime = Some(initialized);
                                }
                                Err(error) => {
                                    set_status(&worker_status, ObsRuntimeStatus::Failed(error))
                                }
                            }
                        }
                        Command::Initialize => {}
                        Command::Shutdown => break,
                    }
                }
                drop(runtime);
                set_status(&worker_status, ObsRuntimeStatus::Stopped);
            })
            .expect("OBS runtime worker thread should start");

        Self {
            sender,
            status,
            worker: Some(worker),
        }
    }
}

impl ObsRuntimeService {
    pub fn initialize(&self) {
        let current = self.status();
        if matches!(
            current,
            ObsRuntimeStatus::Starting | ObsRuntimeStatus::Initialized { .. }
        ) {
            return;
        }
        set_status(&self.status, ObsRuntimeStatus::Starting);
        if let Err(error) = self.sender.send(Command::Initialize) {
            set_status(
                &self.status,
                ObsRuntimeStatus::Failed(format!("could not start OBS worker: {error}")),
            );
        }
    }

    pub fn status(&self) -> ObsRuntimeStatus {
        self.status
            .lock()
            .map(|status| status.clone())
            .unwrap_or_else(|_| ObsRuntimeStatus::Failed("OBS status lock was poisoned".to_owned()))
    }
}

impl Drop for ObsRuntimeService {
    fn drop(&mut self) {
        let _ = self.sender.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn set_status(status: &Mutex<ObsRuntimeStatus>, next: ObsRuntimeStatus) {
    if let Ok(mut status) = status.lock() {
        *status = next;
    }
}

struct RuntimePaths {
    library: PathBuf,
    module_path: PathBuf,
    module_data_path: PathBuf,
    data_path: PathBuf,
}

struct ObsRuntime {
    _library: Library,
    shutdown: Shutdown,
    version: String,
}

impl ObsRuntime {
    fn initialize() -> Result<Self, String> {
        let paths = resolve_runtime_paths()?;
        let library = unsafe { Library::new(&paths.library) }
            .map_err(|error| format!("could not load {}: {error}", paths.library.display()))?;
        let startup = unsafe { symbol::<Startup>(&library, b"obs_startup\0")? };
        let shutdown = unsafe { symbol::<Shutdown>(&library, b"obs_shutdown\0")? };
        let is_initialized = unsafe { symbol::<IsInitialized>(&library, b"obs_initialized\0")? };
        let get_version = unsafe { symbol::<GetVersion>(&library, b"obs_get_version_string\0")? };
        let add_module_path =
            unsafe { symbol::<AddModulePath>(&library, b"obs_add_module_path\0")? };
        let add_data_path = unsafe { symbol::<AddDataPath>(&library, b"obs_add_data_path\0")? };
        let load_all_modules =
            unsafe { symbol::<LoadAllModules>(&library, b"obs_load_all_modules\0")? };
        let post_load_modules =
            unsafe { symbol::<unsafe extern "C" fn()>(&library, b"obs_post_load_modules\0")? };
        let module_path = path_cstring(&paths.module_path)?;
        let module_data_path = path_cstring(&paths.module_data_path)?;
        let data_path = path_cstring(&paths.data_path)?;

        if unsafe { is_initialized() } {
            return Err("libobs was already initialized by another component".to_owned());
        }

        let locale = CString::new("en-US").expect("static locale has no NUL bytes");
        if !unsafe { startup(locale.as_ptr(), std::ptr::null(), std::ptr::null_mut()) } {
            return Err("obs_startup returned false".to_owned());
        }

        unsafe {
            add_data_path(data_path.as_ptr());
            add_module_path(module_path.as_ptr(), module_data_path.as_ptr());
            load_all_modules();
            post_load_modules();
        }

        let version_ptr = unsafe { get_version() };
        if version_ptr.is_null() {
            unsafe { shutdown() };
            return Err("obs_get_version_string returned null".to_owned());
        }
        let version = unsafe { CStr::from_ptr(version_ptr) }
            .to_string_lossy()
            .into_owned();
        if !SUPPORTED_OBS_VERSIONS.contains(&version.as_str()) {
            unsafe { shutdown() };
            return Err(format!(
                "expected OBS {}, found {version}; refusing an unverified ABI/runtime",
                SUPPORTED_OBS_VERSIONS.join(" or OBS ")
            ));
        }

        Ok(Self {
            _library: library,
            shutdown,
            version,
        })
    }
}

impl Drop for ObsRuntime {
    fn drop(&mut self) {
        unsafe { (self.shutdown)() };
    }
}

unsafe fn symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
    // The caller keeps `library` alive alongside every copied function pointer.
    let symbol = unsafe { library.get::<T>(name) }
        .map_err(|error| format!("libobs is missing {}: {error}", symbol_name(name)))?;
    Ok(*symbol)
}

fn symbol_name(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_suffix(&[0]).unwrap_or(bytes)).into_owned()
}

fn path_cstring(path: &Path) -> Result<CString, String> {
    CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| format!("OBS path contains a NUL byte: {}", path.display()))
}

fn runtime_path_exists(path: &Path) -> bool {
    if path.file_name().is_some_and(|name| name == "%module%") {
        path.parent().is_some_and(Path::exists)
    } else {
        path.exists()
    }
}

#[cfg(windows)]
fn resolve_runtime_paths() -> Result<RuntimePaths, String> {
    let base = std::env::current_exe()
        .map_err(|error| format!("could not locate the app directory: {error}"))?
        .parent()
        .ok_or_else(|| "could not locate the app directory".to_owned())?
        .to_path_buf();
    let library = base.join("obs.dll");
    if !library.is_file() {
        return Err(format!("{} was not found beside Segra", library.display()));
    }

    // Segra currently ships OBS 32.2.2's flat layout. The core/ layout belongs to
    // OBS 33+ and is deliberately not accepted by this compatibility milestone.
    let module_path = base.join("obs-plugins").join("64bit");
    let module_data_path = base.join("data").join("obs-plugins").join("%module%");
    let data_path = base.join("data").join("libobs");
    for (label, path) in [
        ("module directory", &module_path),
        ("module data directory", &module_data_path),
        ("libobs data directory", &data_path),
    ] {
        if !runtime_path_exists(path) {
            return Err(format!("OBS {label} was not found: {}", path.display()));
        }
    }
    Ok(RuntimePaths {
        library,
        module_path,
        module_data_path,
        data_path,
    })
}

#[cfg(target_os = "linux")]
fn resolve_runtime_paths() -> Result<RuntimePaths, String> {
    let library = std::env::var_os("SEGRA_OBS_LIBRARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("libobs.so.0"));
    let module_path = std::env::var_os("SEGRA_OBS_MODULE_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./obs-plugins"));
    let module_data_path = std::env::var_os("SEGRA_OBS_MODULE_DATA_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./data/obs-plugins/%module%"));
    let data_path = std::env::var_os("SEGRA_OBS_DATA_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("./data/libobs"));
    for (label, path) in [
        ("module directory", &module_path),
        ("module data directory", &module_data_path),
        ("libobs data directory", &data_path),
    ] {
        if !runtime_path_exists(path) {
            return Err(format!("OBS {label} was not found: {}", path.display()));
        }
    }
    Ok(RuntimePaths {
        library,
        module_path,
        module_data_path,
        data_path,
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
fn resolve_runtime_paths() -> Result<RuntimePaths, String> {
    Err("the native OBS runtime is not configured for this platform".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_does_not_claim_capture_when_only_libobs_is_loaded() {
        let status = ObsRuntimeStatus::Initialized {
            version: "32.2.2-segra".to_owned(),
        };
        assert!(status.is_initialized());
        assert!(
            status
                .message()
                .contains("capture graph setup is still pending")
        );
    }

    #[test]
    fn accepts_only_the_pinned_upstream_or_segra_obs_build() {
        assert!(SUPPORTED_OBS_VERSIONS.contains(&"32.2.2"));
        assert!(SUPPORTED_OBS_VERSIONS.contains(&"32.2.2-segra"));
        assert!(!SUPPORTED_OBS_VERSIONS.contains(&"32.2.2-segra2"));
        assert!(!SUPPORTED_OBS_VERSIONS.contains(&"32.3.0"));
        assert!(!SUPPORTED_OBS_VERSIONS.contains(&"33.0.0"));
    }

    #[test]
    fn status_messages_explain_missing_runtime() {
        let status = ObsRuntimeStatus::Failed("obs.dll was not found".to_owned());
        assert_eq!(
            status.message(),
            "OBS is unavailable: obs.dll was not found"
        );
        assert!(!status.is_initialized());
    }

    #[test]
    fn symbol_name_removes_the_c_terminator() {
        assert_eq!(symbol_name(b"obs_startup\0"), "obs_startup");
    }

    #[test]
    fn module_data_template_requires_its_parent_directory() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let module_data = directory.path().join("data").join("%module%");
        std::fs::create_dir_all(module_data.parent().expect("module data parent"))
            .expect("create module data parent");
        assert!(runtime_path_exists(&module_data));
        assert!(!runtime_path_exists(
            &directory.path().join("missing").join("%module%")
        ));
    }
}
