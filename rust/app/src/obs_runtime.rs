use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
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
type PostLoadModules = unsafe extern "C" fn();
type SetVideoLevels = unsafe extern "C" fn(f32, f32);
type ResetVideo = unsafe extern "C" fn(*mut ObsVideoInfo) -> c_int;
type ResetAudio = unsafe extern "C" fn(*const ObsAudioInfo) -> bool;

#[repr(C)]
struct ObsVideoInfo {
    graphics_module: *const c_char,
    fps_num: u32,
    fps_den: u32,
    base_width: u32,
    base_height: u32,
    output_width: u32,
    output_height: u32,
    output_format: u32,
    adapter: u32,
    gpu_conversion: bool,
    colorspace: u32,
    range: u32,
    scale_type: u32,
}

#[repr(C)]
struct ObsAudioInfo {
    samples_per_sec: u32,
    speakers: u32,
}

const IDLE_CANVAS_WIDTH: u32 = 64;
const IDLE_CANVAS_HEIGHT: u32 = 36;
const IDLE_FPS: u32 = 2;
const AUDIO_SAMPLE_RATE: u32 = 44_100;
const SPEAKERS_STEREO: u32 = 2;
const VIDEO_FORMAT_NV12: u32 = 2;
const OBS_SCALE_BILINEAR: u32 = 3;
const SDR_WHITE_LEVEL: f32 = 300.0;
const HDR_NOMINAL_PEAK_LEVEL: f32 = 1000.0;

// Segra's pinned archive is built from the OBS 32.2.2 ABI and reports a
// product-specific suffix. Accept only that exact compatibility label or the
// upstream label; a changed minor/major version still needs an ABI review.
const SUPPORTED_OBS_VERSIONS: [&str; 2] = ["32.2.2", "32.2.2-segra"];

fn idle_video_info(graphics_module: &CStr) -> ObsVideoInfo {
    ObsVideoInfo {
        graphics_module: graphics_module.as_ptr(),
        fps_num: IDLE_FPS,
        fps_den: 1,
        base_width: IDLE_CANVAS_WIDTH,
        base_height: IDLE_CANVAS_HEIGHT,
        output_width: IDLE_CANVAS_WIDTH,
        output_height: IDLE_CANVAS_HEIGHT,
        output_format: VIDEO_FORMAT_NV12,
        adapter: 0,
        gpu_conversion: true,
        colorspace: 0,
        range: 0,
        scale_type: OBS_SCALE_BILINEAR,
    }
}

fn idle_audio_info() -> ObsAudioInfo {
    ObsAudioInfo {
        samples_per_sec: AUDIO_SAMPLE_RATE,
        speakers: SPEAKERS_STEREO,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ObsRuntimeStatus {
    #[default]
    NotStarted,
    Starting,
    Initialized {
        version: String,
    },
    CanvasReady {
        version: String,
    },
    Failed(String),
    Stopped,
}

impl ObsRuntimeStatus {
    pub fn message(&self) -> String {
        match self {
            Self::NotStarted => "OBS runtime has not been started".to_owned(),
            Self::Starting => "Starting OBS and configuring capture basics…".to_owned(),
            Self::Initialized { version } => {
                format!("OBS {version} loaded; configuring its idle canvas and audio")
            }
            Self::CanvasReady { version } => {
                format!(
                    "OBS {version} idle canvas and audio are ready; capture sources and outputs are still pending"
                )
            }
            Self::Failed(error) => format!("OBS is unavailable: {error}"),
            Self::Stopped => "OBS runtime stopped".to_owned(),
        }
    }

    pub fn is_initialized(&self) -> bool {
        matches!(self, Self::Initialized { .. } | Self::CanvasReady { .. })
    }
}

enum Command {
    Initialize { configure_canvas: bool },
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
                        Command::Initialize { configure_canvas } => {
                            if runtime.is_none() {
                                match ObsRuntime::initialize() {
                                    Ok(initialized) => runtime = Some(initialized),
                                    Err(error) => {
                                        set_status(&worker_status, ObsRuntimeStatus::Failed(error));
                                        continue;
                                    }
                                }
                            }
                            let status = if configure_canvas {
                                match configure_runtime(&mut runtime) {
                                    Ok(version) => ObsRuntimeStatus::CanvasReady { version },
                                    Err(error) => {
                                        drop(runtime.take());
                                        ObsRuntimeStatus::Failed(error)
                                    }
                                }
                            } else {
                                match runtime.as_mut() {
                                    Some(initialized) => {
                                        initialized.load_modules();
                                        ObsRuntimeStatus::Initialized {
                                            version: initialized.version.clone(),
                                        }
                                    }
                                    None => ObsRuntimeStatus::Failed(
                                        "OBS startup did not create a runtime".to_owned(),
                                    ),
                                }
                            };
                            set_status(&worker_status, status);
                        }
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
        self.start(false);
    }

    pub fn initialize_capture(&self) {
        self.start(true);
    }

    fn start(&self, configure_canvas: bool) {
        let current = self.status();
        if matches!(
            current,
            ObsRuntimeStatus::Starting | ObsRuntimeStatus::CanvasReady { .. }
        ) {
            return;
        }
        set_status(&self.status, ObsRuntimeStatus::Starting);
        if let Err(error) = self.sender.send(Command::Initialize { configure_canvas }) {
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

fn configure_runtime(runtime: &mut Option<ObsRuntime>) -> Result<String, String> {
    let initialized = runtime
        .as_mut()
        .ok_or_else(|| "OBS startup did not create a runtime".to_owned())?;
    initialized.configure_idle_canvas()?;
    initialized.load_modules();
    Ok(initialized.version.clone())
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
    reset_video: ResetVideo,
    reset_audio: ResetAudio,
    set_video_levels: SetVideoLevels,
    load_all_modules: LoadAllModules,
    post_load_modules: PostLoadModules,
    version: String,
    modules_loaded: bool,
    #[cfg(windows)]
    com_initialized: bool,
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
            unsafe { symbol::<PostLoadModules>(&library, b"obs_post_load_modules\0")? };
        let reset_video = unsafe { symbol::<ResetVideo>(&library, b"obs_reset_video\0")? };
        let reset_audio = unsafe { symbol::<ResetAudio>(&library, b"obs_reset_audio\0")? };
        let set_video_levels =
            unsafe { symbol::<SetVideoLevels>(&library, b"obs_set_video_levels\0")? };
        let module_path = obs_path_cstring(&paths.module_path)?;
        let module_data_path = obs_path_cstring(&paths.module_data_path)?;
        let data_path = obs_path_cstring(&paths.data_path)?;

        if unsafe { is_initialized() } {
            return Err("libobs was already initialized by another component".to_owned());
        }

        let com_initialized = initialize_com_for_obs();
        let locale = CString::new("en-US").expect("static locale has no NUL bytes");
        if !unsafe { startup(locale.as_ptr(), std::ptr::null(), std::ptr::null_mut()) } {
            uninitialize_com_for_obs(com_initialized);
            return Err("obs_startup returned false".to_owned());
        }

        unsafe {
            add_data_path(data_path.as_ptr());
            add_module_path(module_path.as_ptr(), module_data_path.as_ptr());
        }

        let version_ptr = unsafe { get_version() };
        if version_ptr.is_null() {
            unsafe { shutdown() };
            uninitialize_com_for_obs(com_initialized);
            return Err("obs_get_version_string returned null".to_owned());
        }
        let version = unsafe { CStr::from_ptr(version_ptr) }
            .to_string_lossy()
            .into_owned();
        if !SUPPORTED_OBS_VERSIONS.contains(&version.as_str()) {
            unsafe { shutdown() };
            uninitialize_com_for_obs(com_initialized);
            return Err(format!(
                "expected OBS {}, found {version}; refusing an unverified ABI/runtime",
                SUPPORTED_OBS_VERSIONS.join(" or OBS ")
            ));
        }

        Ok(Self {
            _library: library,
            shutdown,
            reset_video,
            reset_audio,
            set_video_levels,
            load_all_modules,
            post_load_modules,
            version,
            modules_loaded: false,
            #[cfg(windows)]
            com_initialized,
        })
    }

    fn configure_idle_canvas(&self) -> Result<(), String> {
        let graphics_module = graphics_module_name();
        let graphics_module = CString::new(graphics_module)
            .map_err(|_| "OBS graphics module contains a NUL byte".to_owned())?;
        let mut video = idle_video_info(&graphics_module);
        let video_result = unsafe { (self.reset_video)(&mut video) };
        if video_result != 0 {
            return Err(format!(
                "obs_reset_video failed with status {video_result} for the {IDLE_CANVAS_WIDTH}x{IDLE_CANVAS_HEIGHT} idle canvas"
            ));
        }
        unsafe { (self.set_video_levels)(SDR_WHITE_LEVEL, HDR_NOMINAL_PEAK_LEVEL) };

        let audio = idle_audio_info();
        if !unsafe { (self.reset_audio)(&audio) } {
            return Err(format!(
                "obs_reset_audio rejected the {AUDIO_SAMPLE_RATE} Hz stereo configuration"
            ));
        }
        Ok(())
    }

    fn load_modules(&mut self) {
        if self.modules_loaded {
            return;
        }
        unsafe {
            (self.load_all_modules)();
            (self.post_load_modules)();
        }
        self.modules_loaded = true;
    }
}

#[cfg(windows)]
fn graphics_module_name() -> &'static str {
    "libobs-d3d11"
}

#[cfg(target_os = "linux")]
fn graphics_module_name() -> &'static str {
    "libobs-opengl"
}

#[cfg(not(any(windows, target_os = "linux")))]
fn graphics_module_name() -> &'static str {
    ""
}

impl Drop for ObsRuntime {
    fn drop(&mut self) {
        unsafe { (self.shutdown)() };
        #[cfg(windows)]
        uninitialize_com_for_obs(self.com_initialized);
    }
}

#[cfg(windows)]
fn initialize_com_for_obs() -> bool {
    use windows_sys::Win32::System::Com::{
        COINIT_DISABLE_OLE1DDE, COINIT_MULTITHREADED, CoInitializeEx,
    };

    let flags = (COINIT_MULTITHREADED | COINIT_DISABLE_OLE1DDE) as u32;
    let result = unsafe { CoInitializeEx(std::ptr::null(), flags) };
    result == 0 || result == 1
}

#[cfg(not(windows))]
fn initialize_com_for_obs() -> bool {
    false
}

#[cfg(windows)]
fn uninitialize_com_for_obs(initialized: bool) {
    if initialized {
        unsafe { windows_sys::Win32::System::Com::CoUninitialize() };
    }
}

#[cfg(not(windows))]
fn uninitialize_com_for_obs(_initialized: bool) {}

unsafe fn symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
    // The caller keeps `library` alive alongside every copied function pointer.
    let symbol = unsafe { library.get::<T>(name) }
        .map_err(|error| format!("libobs is missing {}: {error}", symbol_name(name)))?;
    Ok(*symbol)
}

fn symbol_name(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes.strip_suffix(&[0]).unwrap_or(bytes)).into_owned()
}

fn obs_path_cstring(path: &Path) -> Result<CString, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| format!("could not resolve OBS path {}: {error}", path.display()))?
            .join(path)
    };
    let mut normalized = absolute.to_string_lossy().replace('\\', "/");
    if !normalized.ends_with('/') {
        normalized.push('/');
    }
    CString::new(normalized.as_bytes())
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
        assert!(status.message().contains("configuring its idle canvas"));
    }

    #[test]
    fn canvas_ready_status_still_does_not_claim_recording_or_sources() {
        let status = ObsRuntimeStatus::CanvasReady {
            version: "32.2.2-segra".to_owned(),
        };
        assert!(status.is_initialized());
        assert!(
            status
                .message()
                .contains("capture sources and outputs are still pending")
        );
    }

    #[test]
    fn video_and_audio_abi_layout_matches_obs_32_2_2_headers() {
        assert_eq!(std::mem::size_of::<ObsAudioInfo>(), 8);
        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(std::mem::offset_of!(ObsVideoInfo, fps_num), 8);
            assert_eq!(std::mem::offset_of!(ObsVideoInfo, gpu_conversion), 40);
            assert_eq!(std::mem::offset_of!(ObsVideoInfo, colorspace), 44);
            assert_eq!(std::mem::size_of::<ObsVideoInfo>(), 56);
        }
        #[cfg(target_pointer_width = "32")]
        {
            assert_eq!(std::mem::offset_of!(ObsVideoInfo, fps_num), 4);
            assert_eq!(std::mem::offset_of!(ObsVideoInfo, gpu_conversion), 36);
            assert_eq!(std::mem::offset_of!(ObsVideoInfo, colorspace), 40);
            assert_eq!(std::mem::size_of::<ObsVideoInfo>(), 52);
        }
    }

    #[test]
    fn idle_canvas_and_audio_match_the_csharp_recorder_baseline() {
        let graphics_module = CString::new(graphics_module_name()).expect("valid module name");
        let video = idle_video_info(&graphics_module);
        assert_eq!(video.graphics_module, graphics_module.as_ptr());
        assert_eq!((video.fps_num, video.fps_den), (2, 1));
        assert_eq!((video.base_width, video.base_height), (64, 36));
        assert_eq!((video.output_width, video.output_height), (64, 36));
        assert_eq!(video.output_format, 2); // VIDEO_FORMAT_NV12
        assert!(video.gpu_conversion);
        assert_eq!(
            (video.colorspace, video.range, video.scale_type),
            (0, 0, OBS_SCALE_BILINEAR)
        );

        let audio = idle_audio_info();
        assert_eq!(audio.samples_per_sec, 44_100);
        assert_eq!(audio.speakers, 2); // SPEAKERS_STEREO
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

    #[test]
    fn obs_directory_paths_are_absolute_forward_slash_and_terminated() {
        let path = obs_path_cstring(Path::new("./data/obs-plugins/%module%"))
            .expect("normalize module data path");
        let normalized = path.to_string_lossy();
        assert!(normalized.starts_with('/'));
        assert!(normalized.contains("/data/obs-plugins/%module%/"));
        assert!(!normalized.contains('\\'));
        assert!(normalized.ends_with('/'));
    }
}
