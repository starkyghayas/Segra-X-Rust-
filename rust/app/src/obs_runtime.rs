use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
type ObsDataCreate = unsafe extern "C" fn() -> *mut c_void;
type ObsDataRelease = unsafe extern "C" fn(*mut c_void);
type ObsDataSetInt = unsafe extern "C" fn(*mut c_void, *const c_char, i64);
type ObsDataSetString = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char);
type ObsDataSetBool = unsafe extern "C" fn(*mut c_void, *const c_char, bool);
type ObsSourceCreate =
    unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void, *mut c_void) -> *mut c_void;
type ObsSourceRelease = unsafe extern "C" fn(*mut c_void);
type ObsSceneCreate = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type ObsSceneAdd = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
type ObsSceneGetSource = unsafe extern "C" fn(*const c_void) -> *mut c_void;
type ObsSceneRelease = unsafe extern "C" fn(*mut c_void);
type ObsSetOutputSource = unsafe extern "C" fn(u32, *mut c_void);
type ObsVideoEncoderCreate =
    unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void, *mut c_void) -> *mut c_void;
type ObsAudioEncoderCreate = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *mut c_void,
    usize,
    *mut c_void,
) -> *mut c_void;
type ObsGetVideo = unsafe extern "C" fn() -> *mut c_void;
type ObsGetAudio = unsafe extern "C" fn() -> *mut c_void;
type ObsEncoderSetVideo = unsafe extern "C" fn(*mut c_void, *mut c_void);
type ObsEncoderSetAudio = unsafe extern "C" fn(*mut c_void, *mut c_void);
type ObsEncoderRelease = unsafe extern "C" fn(*mut c_void);
type ObsOutputCreate =
    unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void, *mut c_void) -> *mut c_void;
type ObsOutputSetVideoEncoder = unsafe extern "C" fn(*mut c_void, *mut c_void);
type ObsOutputSetAudioEncoder = unsafe extern "C" fn(*mut c_void, *mut c_void, usize);
type ObsOutputStart = unsafe extern "C" fn(*mut c_void) -> bool;
type ObsOutputStop = unsafe extern "C" fn(*mut c_void);
type ObsOutputForceStop = unsafe extern "C" fn(*mut c_void);
type ObsOutputActive = unsafe extern "C" fn(*const c_void) -> bool;
type ObsOutputGetLastError = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type ObsOutputRelease = unsafe extern "C" fn(*mut c_void);
type ObsOutputGetSignalHandler = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type ObsOutputGetProcHandler = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type ObsProcHandlerCall = unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> bool;
type ObsSignalCallback = unsafe extern "C" fn(*mut c_void, *mut c_void);
type SignalHandlerConnectRef =
    unsafe extern "C" fn(*mut c_void, *const c_char, ObsSignalCallback, *mut c_void);
type SignalHandlerDisconnect = SignalHandlerConnectRef;
type ObsCalldataGetString =
    unsafe extern "C" fn(*const c_void, *const c_char, *mut *const c_char) -> bool;

/// `calldata_t` as laid out in `libobs/callback/calldata.h`. OBS creates it with a
/// static-inline helper (`bzalloc`), so `calldata_create`/`calldata_destroy` are not
/// exported from `obs.dll`; the same zeroed allocation is reproduced here.
#[repr(C)]
struct ObsCalldata {
    stack: *mut u8,
    size: usize,
    capacity: usize,
    fixed: bool,
}

unsafe extern "C" {
    fn calloc(count: usize, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
}

unsafe fn calldata_create() -> *mut c_void {
    unsafe { calloc(1, std::mem::size_of::<ObsCalldata>()) }
}

unsafe fn calldata_destroy(calldata: *mut c_void) {
    if calldata.is_null() {
        return;
    }
    let calldata = calldata.cast::<ObsCalldata>();
    unsafe {
        if !(*calldata).fixed && !(*calldata).stack.is_null() {
            free((*calldata).stack.cast::<c_void>());
        }
        free(calldata.cast::<c_void>());
    }
}

#[derive(Clone, Copy)]
struct ObsApi {
    data_create: ObsDataCreate,
    data_release: ObsDataRelease,
    data_set_int: ObsDataSetInt,
    data_set_string: ObsDataSetString,
    data_set_bool: ObsDataSetBool,
    source_create: ObsSourceCreate,
    source_release: ObsSourceRelease,
    scene_create: ObsSceneCreate,
    scene_add: ObsSceneAdd,
    scene_get_source: ObsSceneGetSource,
    scene_release: ObsSceneRelease,
    set_output_source: ObsSetOutputSource,
    video_encoder_create: ObsVideoEncoderCreate,
    audio_encoder_create: ObsAudioEncoderCreate,
    get_video: ObsGetVideo,
    get_audio: ObsGetAudio,
    encoder_set_video: ObsEncoderSetVideo,
    encoder_set_audio: ObsEncoderSetAudio,
    encoder_release: ObsEncoderRelease,
    output_create: ObsOutputCreate,
    output_set_video_encoder: ObsOutputSetVideoEncoder,
    output_set_audio_encoder: ObsOutputSetAudioEncoder,
    output_start: ObsOutputStart,
    output_stop: ObsOutputStop,
    output_force_stop: ObsOutputForceStop,
    output_active: ObsOutputActive,
    output_get_last_error: ObsOutputGetLastError,
    output_release: ObsOutputRelease,
    output_get_signal_handler: ObsOutputGetSignalHandler,
    output_get_proc_handler: ObsOutputGetProcHandler,
    proc_handler_call: ObsProcHandlerCall,
    signal_handler_connect_ref: SignalHandlerConnectRef,
    signal_handler_disconnect: SignalHandlerDisconnect,
    calldata_get_string: ObsCalldataGetString,
}

impl ObsApi {
    unsafe fn load(library: &Library) -> Result<Self, String> {
        Ok(Self {
            data_create: unsafe { symbol(library, b"obs_data_create\0")? },
            data_release: unsafe { symbol(library, b"obs_data_release\0")? },
            data_set_int: unsafe { symbol(library, b"obs_data_set_int\0")? },
            data_set_string: unsafe { symbol(library, b"obs_data_set_string\0")? },
            data_set_bool: unsafe { symbol(library, b"obs_data_set_bool\0")? },
            source_create: unsafe { symbol(library, b"obs_source_create\0")? },
            source_release: unsafe { symbol(library, b"obs_source_release\0")? },
            scene_create: unsafe { symbol(library, b"obs_scene_create\0")? },
            scene_add: unsafe { symbol(library, b"obs_scene_add\0")? },
            scene_get_source: unsafe { symbol(library, b"obs_scene_get_source\0")? },
            scene_release: unsafe { symbol(library, b"obs_scene_release\0")? },
            set_output_source: unsafe { symbol(library, b"obs_set_output_source\0")? },
            video_encoder_create: unsafe { symbol(library, b"obs_video_encoder_create\0")? },
            audio_encoder_create: unsafe { symbol(library, b"obs_audio_encoder_create\0")? },
            get_video: unsafe { symbol(library, b"obs_get_video\0")? },
            get_audio: unsafe { symbol(library, b"obs_get_audio\0")? },
            encoder_set_video: unsafe { symbol(library, b"obs_encoder_set_video\0")? },
            encoder_set_audio: unsafe { symbol(library, b"obs_encoder_set_audio\0")? },
            encoder_release: unsafe { symbol(library, b"obs_encoder_release\0")? },
            output_create: unsafe { symbol(library, b"obs_output_create\0")? },
            output_set_video_encoder: unsafe {
                symbol(library, b"obs_output_set_video_encoder\0")?
            },
            output_set_audio_encoder: unsafe {
                symbol(library, b"obs_output_set_audio_encoder\0")?
            },
            output_start: unsafe { symbol(library, b"obs_output_start\0")? },
            output_stop: unsafe { symbol(library, b"obs_output_stop\0")? },
            output_force_stop: unsafe { symbol(library, b"obs_output_force_stop\0")? },
            output_active: unsafe { symbol(library, b"obs_output_active\0")? },
            output_get_last_error: unsafe { symbol(library, b"obs_output_get_last_error\0")? },
            output_release: unsafe { symbol(library, b"obs_output_release\0")? },
            output_get_signal_handler: unsafe {
                symbol(library, b"obs_output_get_signal_handler\0")?
            },
            output_get_proc_handler: unsafe { symbol(library, b"obs_output_get_proc_handler\0")? },
            proc_handler_call: unsafe { symbol(library, b"proc_handler_call\0")? },
            signal_handler_connect_ref: unsafe {
                symbol(library, b"signal_handler_connect_ref\0")?
            },
            signal_handler_disconnect: unsafe { symbol(library, b"signal_handler_disconnect\0")? },
            calldata_get_string: unsafe { symbol(library, b"calldata_get_string\0")? },
        })
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RecordingVideoConfig {
    base_width: u32,
    base_height: u32,
    output_width: u32,
    output_height: u32,
    frame_rate: u32,
}

impl RecordingVideoConfig {
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    fn for_display(
        base_width: u32,
        base_height: u32,
        resolution: &str,
        frame_rate: i64,
        stretch_4_by_3: bool,
    ) -> Self {
        let base_width = base_width.max(4);
        let base_height = base_height.max(4);
        let max_height = match resolution {
            "720p" => 720,
            "1440p" => 1440,
            "4K" => 2160,
            _ => 1080,
        };
        let ratio = f64::from(base_width) / f64::from(base_height);
        let is_4_by_3 = (ratio - 4.0 / 3.0).abs() < 0.1 && stretch_4_by_3;
        let mut output_width = if is_4_by_3 {
            (f64::from(base_height) * (16.0 / 9.0)).round() as u32
        } else {
            base_width
        };
        let mut output_height = base_height;
        if output_height > max_height {
            let scale = f64::from(max_height) / f64::from(output_height);
            output_width = (f64::from(output_width) * scale).round() as u32;
            output_height = max_height;
        }
        output_width = ((output_width + 2) / 4 * 4).max(4);
        output_height = ((output_height + 2) / 4 * 4).max(4);
        Self {
            base_width,
            base_height,
            output_width,
            output_height,
            frame_rate: frame_rate.clamp(1, 240) as u32,
        }
    }
}

#[derive(Debug, Clone)]
struct ManualSessionRequest {
    output_path: PathBuf,
    metadata_directory: PathBuf,
    replay_buffer_directory: PathBuf,
    replay_metadata_directory: PathBuf,
    created_at_unix_seconds: u64,
    capture_target: DisplayCaptureTarget,
    video: RecordingVideoConfig,
    rate_control: String,
    bitrate_kbps: i64,
    min_bitrate_kbps: i64,
    max_bitrate_kbps: i64,
    crf: i64,
    cq_level: i64,
    replay_buffer_duration_seconds: i64,
    replay_buffer_max_size_mb: i64,
    clear_replay_buffer_after_save: bool,
}

impl ManualSessionRequest {
    #[cfg(not(windows))]
    fn from_settings(_settings: &crate::SettingsDocument) -> Result<Self, String> {
        Err("manual display recording is currently implemented for Windows only".to_owned())
    }

    #[cfg(windows)]
    fn from_settings(settings: &crate::SettingsDocument) -> Result<Self, String> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("system clock is before the Unix epoch: {error}"))?;
        let content_root = settings
            .string_value("contentFolder")
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .or_else(default_content_folder)
            .ok_or_else(|| "set a content folder before recording".to_owned())?;
        let cache_root = settings
            .string_value("cacheFolder")
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| settings.path().parent().map(Path::to_path_buf))
            .ok_or_else(|| "set a cache folder before recording".to_owned())?;
        let target = primary_display_target()?;
        let video = RecordingVideoConfig::for_display(
            target.width,
            target.height,
            settings.string_value("resolution").unwrap_or("1080p"),
            settings.int_value("frameRate", 60),
            settings.bool_value("stretch4By3", true),
        );
        let rate_control = settings
            .string_value("rateControl")
            .unwrap_or("VBR")
            .to_ascii_uppercase();
        let rate_control = match rate_control.as_str() {
            "CBR" | "VBR" | "CRF" | "CQP" => rate_control,
            _ => "VBR".to_owned(),
        };
        let output_directory = content_root.join("Full Sessions").join("Manual Recording");
        let replay_buffer_directory = content_root.join("Replay Buffers").join("Manual Recording");
        let output_path = output_directory.join(format!("segra-{}.mp4", timestamp.as_millis()));
        Ok(Self {
            output_path,
            metadata_directory: cache_root.join("metadata").join("Full Sessions"),
            replay_buffer_directory,
            replay_metadata_directory: cache_root.join("metadata").join("Replay Buffers"),
            created_at_unix_seconds: timestamp.as_secs(),
            capture_target: target,
            video,
            rate_control,
            bitrate_kbps: settings.int_value("bitrate", 50).clamp(1, 300) * 1000,
            min_bitrate_kbps: settings.int_value("minBitrate", 35).clamp(1, 300) * 1000,
            max_bitrate_kbps: settings.int_value("maxBitrate", 70).clamp(1, 300) * 1000,
            crf: settings.int_value("crfValue", 23).clamp(0, 51),
            cq_level: settings.int_value("cqLevel", 20).clamp(0, 51),
            replay_buffer_duration_seconds: settings
                .int_value("replayBufferDuration", 30)
                .clamp(5, 600),
            replay_buffer_max_size_mb: settings
                .int_value("replayBufferMaxSize", 1000)
                .clamp(100, 5000),
            clear_replay_buffer_after_save: settings.bool_value("clearReplayBufferAfterSave", true),
        })
    }
}

fn recording_video_info(graphics_module: &CStr, config: RecordingVideoConfig) -> ObsVideoInfo {
    ObsVideoInfo {
        graphics_module: graphics_module.as_ptr(),
        fps_num: config.frame_rate,
        fps_den: 1,
        base_width: config.base_width,
        base_height: config.base_height,
        output_width: config.output_width,
        output_height: config.output_height,
        output_format: VIDEO_FORMAT_NV12,
        adapter: 0,
        gpu_conversion: true,
        colorspace: 0,
        range: 0,
        scale_type: OBS_SCALE_BILINEAR,
    }
}

struct ObsDataHandle {
    raw: *mut c_void,
    release: ObsDataRelease,
}

impl ObsDataHandle {
    fn new(api: &ObsApi) -> Result<Self, String> {
        let raw = unsafe { (api.data_create)() };
        if raw.is_null() {
            return Err("libobs could not allocate settings data".to_owned());
        }
        Ok(Self {
            raw,
            release: api.data_release,
        })
    }

    fn set_int(&self, api: &ObsApi, key: &str, value: i64) -> Result<(), String> {
        let key =
            CString::new(key).map_err(|_| "OBS setting key contains a NUL byte".to_owned())?;
        unsafe { (api.data_set_int)(self.raw, key.as_ptr(), value) };
        Ok(())
    }

    fn set_string(&self, api: &ObsApi, key: &str, value: &str) -> Result<(), String> {
        let key =
            CString::new(key).map_err(|_| "OBS setting key contains a NUL byte".to_owned())?;
        let value =
            CString::new(value).map_err(|_| "OBS setting value contains a NUL byte".to_owned())?;
        unsafe { (api.data_set_string)(self.raw, key.as_ptr(), value.as_ptr()) };
        Ok(())
    }

    fn set_bool(&self, api: &ObsApi, key: &str, value: bool) -> Result<(), String> {
        let key =
            CString::new(key).map_err(|_| "OBS setting key contains a NUL byte".to_owned())?;
        unsafe { (api.data_set_bool)(self.raw, key.as_ptr(), value) };
        Ok(())
    }
}

impl Drop for ObsDataHandle {
    fn drop(&mut self) {
        unsafe { (self.release)(self.raw) };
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
    StartingRecording {
        version: String,
    },
    Recording {
        version: String,
        path: PathBuf,
    },
    RecordingStopFailed {
        version: String,
        path: PathBuf,
        error: String,
    },
    StoppingRecording {
        version: String,
    },
    SessionSaved {
        version: String,
        path: PathBuf,
    },
    StartingReplayBuffer {
        version: String,
    },
    ReplayBuffering {
        version: String,
        directory: PathBuf,
    },
    SavingReplayBuffer {
        version: String,
        directory: PathBuf,
    },
    ReplayBufferSaved {
        version: String,
        path: PathBuf,
        directory: PathBuf,
    },
    ReplayBufferSaveFailed {
        version: String,
        directory: PathBuf,
        error: String,
    },
    StoppingReplayBuffer {
        version: String,
        directory: PathBuf,
    },
    ReplayBufferStopFailed {
        version: String,
        directory: PathBuf,
        error: String,
    },
    ReplayBufferStopped {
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
            Self::CanvasReady { version } => canvas_ready_message(version),
            Self::StartingRecording { version } => {
                format!("OBS {version} is starting a manual desktop session")
            }
            Self::Recording { version, path } => {
                format!("OBS {version} is recording to {}", path.display())
            }
            Self::RecordingStopFailed {
                version,
                path,
                error,
            } => format!(
                "OBS {version} could not stop the session at {}: {error}",
                path.display()
            ),
            Self::StoppingRecording { version } => {
                format!("OBS {version} is saving the stopped session")
            }
            Self::SessionSaved { version, path } => {
                format!("OBS {version} saved the session to {}", path.display())
            }
            Self::StartingReplayBuffer { version } => {
                format!("OBS {version} is starting the replay buffer")
            }
            Self::ReplayBuffering { version, directory } => format!(
                "OBS {version} is buffering replays for saving under {}",
                directory.display()
            ),
            Self::SavingReplayBuffer { version, directory } => format!(
                "OBS {version} is saving a replay buffer file under {}",
                directory.display()
            ),
            Self::ReplayBufferSaved { version, path, .. } => {
                format!("OBS {version} saved the replay to {}", path.display())
            }
            Self::ReplayBufferSaveFailed {
                version,
                directory,
                error,
            } => format!(
                "OBS {version} could not save a replay under {}: {error}",
                directory.display()
            ),
            Self::StoppingReplayBuffer { version, directory } => format!(
                "OBS {version} is stopping the replay buffer in {}",
                directory.display()
            ),
            Self::ReplayBufferStopFailed {
                version,
                directory,
                error,
            } => format!(
                "OBS {version} could not stop the replay buffer in {}: {error}",
                directory.display()
            ),
            Self::ReplayBufferStopped { version } => {
                format!("OBS {version} stopped the replay buffer")
            }
            Self::Failed(error) => format!("OBS is unavailable: {error}"),
            Self::Stopped => "OBS runtime stopped".to_owned(),
        }
    }

    pub fn is_initialized(&self) -> bool {
        matches!(
            self,
            Self::Initialized { .. }
                | Self::CanvasReady { .. }
                | Self::StartingRecording { .. }
                | Self::Recording { .. }
                | Self::RecordingStopFailed { .. }
                | Self::StoppingRecording { .. }
                | Self::SessionSaved { .. }
                | Self::StartingReplayBuffer { .. }
                | Self::ReplayBuffering { .. }
                | Self::SavingReplayBuffer { .. }
                | Self::ReplayBufferSaved { .. }
                | Self::ReplayBufferSaveFailed { .. }
                | Self::StoppingReplayBuffer { .. }
                | Self::ReplayBufferStopFailed { .. }
                | Self::ReplayBufferStopped { .. }
        )
    }
}

fn can_start_manual_session(status: &ObsRuntimeStatus) -> bool {
    matches!(
        status,
        ObsRuntimeStatus::CanvasReady { .. }
            | ObsRuntimeStatus::SessionSaved { .. }
            | ObsRuntimeStatus::ReplayBufferStopped { .. }
    )
}

fn can_start_replay_buffer(status: &ObsRuntimeStatus) -> bool {
    matches!(
        status,
        ObsRuntimeStatus::CanvasReady { .. }
            | ObsRuntimeStatus::SessionSaved { .. }
            | ObsRuntimeStatus::ReplayBufferStopped { .. }
    )
}

fn can_save_replay_buffer(status: &ObsRuntimeStatus) -> bool {
    matches!(
        status,
        ObsRuntimeStatus::ReplayBuffering { .. }
            | ObsRuntimeStatus::ReplayBufferSaved { .. }
            | ObsRuntimeStatus::ReplayBufferSaveFailed { .. }
    )
}

#[cfg(windows)]
fn canvas_ready_message(version: &str) -> String {
    format!(
        "OBS {version} idle canvas and audio are ready; Windows manual sessions and replay-buffer capture are available"
    )
}

#[cfg(not(windows))]
fn canvas_ready_message(version: &str) -> String {
    format!(
        "OBS {version} idle canvas and audio are ready; Windows manual sessions are available, Linux capture and replay buffers are still pending"
    )
}

enum Command {
    Initialize { configure_canvas: bool },
    StartManualSession(ManualSessionRequest),
    StopManualSession,
    StartReplayBuffer(ManualSessionRequest),
    SaveReplayBuffer,
    StopReplayBuffer,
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
                        Command::StartManualSession(request) => {
                            let status = match runtime.as_mut() {
                                Some(initialized) => {
                                    set_status(
                                        &worker_status,
                                        ObsRuntimeStatus::StartingRecording {
                                            version: initialized.version.clone(),
                                        },
                                    );
                                    match initialized.start_manual_session(request) {
                                        Ok(path) => ObsRuntimeStatus::Recording {
                                            version: initialized.version.clone(),
                                            path,
                                        },
                                        Err(error) => ObsRuntimeStatus::Failed(error),
                                    }
                                }
                                None => ObsRuntimeStatus::Failed(
                                    "start OBS before starting a session recording".to_owned(),
                                ),
                            };
                            set_status(&worker_status, status);
                        }
                        Command::StopManualSession => {
                            let status = match runtime.as_mut() {
                                Some(initialized) => {
                                    set_status(
                                        &worker_status,
                                        ObsRuntimeStatus::StoppingRecording {
                                            version: initialized.version.clone(),
                                        },
                                    );
                                    match initialized.stop_manual_session() {
                                        Ok(Some(path)) => ObsRuntimeStatus::SessionSaved {
                                            version: initialized.version.clone(),
                                            path,
                                        },
                                        Ok(None) => ObsRuntimeStatus::CanvasReady {
                                            version: initialized.version.clone(),
                                        },
                                        Err(error) => match initialized.recording.as_ref() {
                                            Some(recording) => {
                                                ObsRuntimeStatus::RecordingStopFailed {
                                                    version: initialized.version.clone(),
                                                    path: recording.output_path.clone(),
                                                    error,
                                                }
                                            }
                                            None => ObsRuntimeStatus::Failed(error),
                                        },
                                    }
                                }
                                None => ObsRuntimeStatus::Failed(
                                    "OBS runtime is not initialized".to_owned(),
                                ),
                            };
                            set_status(&worker_status, status);
                        }
                        Command::StartReplayBuffer(request) => {
                            let status = match runtime.as_mut() {
                                Some(initialized) => {
                                    set_status(
                                        &worker_status,
                                        ObsRuntimeStatus::StartingReplayBuffer {
                                            version: initialized.version.clone(),
                                        },
                                    );
                                    match initialized.start_replay_buffer(request) {
                                        Ok(directory) => ObsRuntimeStatus::ReplayBuffering {
                                            version: initialized.version.clone(),
                                            directory,
                                        },
                                        Err(error) => ObsRuntimeStatus::Failed(error),
                                    }
                                }
                                None => ObsRuntimeStatus::Failed(
                                    "start OBS before starting a replay buffer".to_owned(),
                                ),
                            };
                            set_status(&worker_status, status);
                        }
                        Command::SaveReplayBuffer => {
                            let status = match runtime.as_mut() {
                                Some(initialized) => {
                                    let version = initialized.version.clone();
                                    let directory = initialized
                                        .replay_buffer
                                        .as_ref()
                                        .map(|buffer| buffer.directory.clone())
                                        .unwrap_or_default();
                                    set_status(
                                        &worker_status,
                                        ObsRuntimeStatus::SavingReplayBuffer {
                                            version: version.clone(),
                                            directory: directory.clone(),
                                        },
                                    );
                                    match initialized.save_replay_buffer() {
                                        Ok(path) => ObsRuntimeStatus::ReplayBufferSaved {
                                            version,
                                            path,
                                            directory,
                                        },
                                        Err(error) => ObsRuntimeStatus::ReplayBufferSaveFailed {
                                            version,
                                            directory,
                                            error,
                                        },
                                    }
                                }
                                None => ObsRuntimeStatus::Failed(
                                    "OBS runtime is not initialized".to_owned(),
                                ),
                            };
                            set_status(&worker_status, status);
                        }
                        Command::StopReplayBuffer => {
                            let status = match runtime.as_mut() {
                                Some(initialized) => {
                                    let version = initialized.version.clone();
                                    let directory = initialized
                                        .replay_buffer
                                        .as_ref()
                                        .map(|buffer| buffer.directory.clone())
                                        .unwrap_or_default();
                                    set_status(
                                        &worker_status,
                                        ObsRuntimeStatus::StoppingReplayBuffer {
                                            version: version.clone(),
                                            directory: directory.clone(),
                                        },
                                    );
                                    match initialized.stop_replay_buffer() {
                                        Ok(()) => ObsRuntimeStatus::ReplayBufferStopped { version },
                                        Err(error) => ObsRuntimeStatus::ReplayBufferStopFailed {
                                            version,
                                            directory,
                                            error,
                                        },
                                    }
                                }
                                None => ObsRuntimeStatus::Failed(
                                    "OBS runtime is not initialized".to_owned(),
                                ),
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

    pub fn start_manual_session(&self, settings: &crate::SettingsDocument) {
        let current_status = self.status();
        if !can_start_manual_session(&current_status) {
            return;
        }
        let version = match current_status {
            ObsRuntimeStatus::CanvasReady { version }
            | ObsRuntimeStatus::SessionSaved { version, .. }
            | ObsRuntimeStatus::ReplayBufferStopped { version } => version,
            _ => return,
        };
        match ManualSessionRequest::from_settings(settings) {
            Ok(request) => {
                set_status(
                    &self.status,
                    ObsRuntimeStatus::StartingRecording { version },
                );
                if let Err(error) = self.sender.send(Command::StartManualSession(request)) {
                    set_status(
                        &self.status,
                        ObsRuntimeStatus::Failed(format!("could not start recording: {error}")),
                    );
                }
            }
            Err(error) => set_status(&self.status, ObsRuntimeStatus::Failed(error)),
        }
    }

    pub fn stop_manual_session(&self) {
        let version = match self.status() {
            ObsRuntimeStatus::Recording { version, .. }
            | ObsRuntimeStatus::RecordingStopFailed { version, .. } => version,
            _ => return,
        };
        {
            set_status(
                &self.status,
                ObsRuntimeStatus::StoppingRecording { version },
            );
            if let Err(error) = self.sender.send(Command::StopManualSession) {
                set_status(
                    &self.status,
                    ObsRuntimeStatus::Failed(format!("could not stop recording: {error}")),
                );
            }
        }
    }

    pub fn start_replay_buffer(&self, settings: &crate::SettingsDocument) {
        if !can_start_replay_buffer(&self.status()) {
            return;
        }
        let version = match self.status() {
            ObsRuntimeStatus::CanvasReady { version }
            | ObsRuntimeStatus::SessionSaved { version, .. }
            | ObsRuntimeStatus::ReplayBufferStopped { version } => version,
            _ => return,
        };
        match ManualSessionRequest::from_settings(settings) {
            Ok(request) => {
                set_status(
                    &self.status,
                    ObsRuntimeStatus::StartingReplayBuffer {
                        version: version.clone(),
                    },
                );
                if let Err(error) = self.sender.send(Command::StartReplayBuffer(request)) {
                    set_status(
                        &self.status,
                        ObsRuntimeStatus::Failed(format!("could not start replay buffer: {error}")),
                    );
                }
            }
            Err(error) => set_status(&self.status, ObsRuntimeStatus::Failed(error)),
        }
    }

    pub fn save_replay_buffer(&self) {
        if !can_save_replay_buffer(&self.status()) {
            return;
        }
        let (version, directory) = match self.status() {
            ObsRuntimeStatus::ReplayBuffering { version, directory }
            | ObsRuntimeStatus::ReplayBufferSaved {
                version, directory, ..
            }
            | ObsRuntimeStatus::ReplayBufferSaveFailed {
                version, directory, ..
            } => (version, directory),
            _ => return,
        };
        set_status(
            &self.status,
            ObsRuntimeStatus::SavingReplayBuffer { version, directory },
        );
        if let Err(error) = self.sender.send(Command::SaveReplayBuffer) {
            set_status(
                &self.status,
                ObsRuntimeStatus::Failed(format!("could not save replay buffer: {error}")),
            );
        }
    }

    pub fn stop_replay_buffer(&self) {
        let (version, directory) = match self.status() {
            ObsRuntimeStatus::ReplayBuffering { version, directory }
            | ObsRuntimeStatus::ReplayBufferSaved {
                version, directory, ..
            }
            | ObsRuntimeStatus::ReplayBufferSaveFailed {
                version, directory, ..
            }
            | ObsRuntimeStatus::ReplayBufferStopFailed {
                version, directory, ..
            } => (version, directory),
            _ => return,
        };
        set_status(
            &self.status,
            ObsRuntimeStatus::StoppingReplayBuffer { version, directory },
        );
        if let Err(error) = self.sender.send(Command::StopReplayBuffer) {
            set_status(
                &self.status,
                ObsRuntimeStatus::Failed(format!("could not stop replay buffer: {error}")),
            );
        }
    }

    fn start(&self, configure_canvas: bool) {
        let current = self.status();
        if matches!(current, ObsRuntimeStatus::Starting) || current.is_initialized() {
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

struct ObsRecording {
    api: ObsApi,
    scene: *mut c_void,
    video_encoder: *mut c_void,
    audio_encoder: *mut c_void,
    output: *mut c_void,
    program_source_set: bool,
    output_path: PathBuf,
    metadata_directory: PathBuf,
    created_at_unix_seconds: u64,
    started_at: Instant,
}

struct ObsReplayBuffer {
    api: ObsApi,
    scene: *mut c_void,
    video_encoder: *mut c_void,
    audio_encoder: *mut c_void,
    output: *mut c_void,
    program_source_set: bool,
    signal_handler: *mut c_void,
    saved_signal_sender: Box<Sender<()>>,
    saved_signal_receiver: std::sync::mpsc::Receiver<()>,
    directory: PathBuf,
    metadata_directory: PathBuf,
    max_duration_seconds: i64,
    clear_after_save: bool,
    started_at: Instant,
}

unsafe extern "C" fn replay_saved_callback(data: *mut c_void, _calldata: *mut c_void) {
    if !data.is_null() {
        let sender = unsafe { &*(data.cast::<Sender<()>>()) };
        let _ = sender.send(());
    }
}

impl ObsReplayBuffer {
    fn new(api: ObsApi, request: &ManualSessionRequest) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            api,
            scene: std::ptr::null_mut(),
            video_encoder: std::ptr::null_mut(),
            audio_encoder: std::ptr::null_mut(),
            output: std::ptr::null_mut(),
            program_source_set: false,
            signal_handler: std::ptr::null_mut(),
            saved_signal_sender: Box::new(sender),
            saved_signal_receiver: receiver,
            directory: request.replay_buffer_directory.clone(),
            metadata_directory: request.replay_metadata_directory.clone(),
            max_duration_seconds: request.replay_buffer_duration_seconds,
            clear_after_save: request.clear_replay_buffer_after_save,
            started_at: Instant::now(),
        }
    }

    fn connect_saved_signal(&mut self) -> Result<(), String> {
        let handler = unsafe { (self.api.output_get_signal_handler)(self.output) };
        if handler.is_null() {
            return Err("OBS replay-buffer output did not expose its signal handler".to_owned());
        }
        let signal = CString::new("saved").expect("static signal name");
        unsafe {
            (self.api.signal_handler_connect_ref)(
                handler,
                signal.as_ptr(),
                replay_saved_callback,
                self.saved_signal_sender.as_mut() as *mut Sender<()> as *mut c_void,
            )
        };
        self.signal_handler = handler;
        Ok(())
    }

    fn start(&mut self) -> Result<(), String> {
        if self.output.is_null() {
            return Err("OBS replay-buffer output was not created".to_owned());
        }
        if !unsafe { (self.api.output_start)(self.output) } {
            return Err(output_error(&self.api, self.output));
        }
        self.started_at = Instant::now();
        Ok(())
    }

    fn save(&mut self) -> Result<PathBuf, String> {
        if self.output.is_null() || !unsafe { (self.api.output_active)(self.output) } {
            return Err("OBS replay buffer is not active".to_owned());
        }
        let proc_handler = unsafe { (self.api.output_get_proc_handler)(self.output) };
        if proc_handler.is_null() {
            return Err("OBS replay buffer did not expose its procedure handler".to_owned());
        }
        let save_proc = CString::new("save").expect("static replay-buffer procedure");
        if !unsafe {
            (self.api.proc_handler_call)(proc_handler, save_proc.as_ptr(), std::ptr::null_mut())
        } {
            return Err("OBS rejected the replay-buffer save request".to_owned());
        }
        self.saved_signal_receiver
            .recv_timeout(Duration::from_secs(15 * 60))
            .map_err(|error| match error {
                std::sync::mpsc::RecvTimeoutError::Timeout => {
                    "OBS did not confirm the replay save within 15 minutes".to_owned()
                }
                std::sync::mpsc::RecvTimeoutError::Disconnected => {
                    "OBS replay-save signal channel was disconnected".to_owned()
                }
            })?;
        let path = self.last_replay_path()?;
        if !path.is_file() {
            return Err(format!(
                "OBS confirmed the replay save but the file is missing: {}",
                path.display()
            ));
        }
        write_replay_metadata(self, &path)?;
        if self.clear_after_save {
            self.restart_after_save()?;
        }
        Ok(path)
    }

    fn last_replay_path(&self) -> Result<PathBuf, String> {
        let proc_handler = unsafe { (self.api.output_get_proc_handler)(self.output) };
        if proc_handler.is_null() {
            return Err("OBS replay buffer did not expose its procedure handler".to_owned());
        }
        let calldata = unsafe { calldata_create() };
        if calldata.is_null() {
            return Err("could not allocate OBS replay path data".to_owned());
        }
        let procedure = CString::new("get_last_replay").expect("static replay-buffer procedure");
        let key = CString::new("path").expect("static OBS calldata key");
        let result = (|| {
            if !unsafe { (self.api.proc_handler_call)(proc_handler, procedure.as_ptr(), calldata) }
            {
                return Err("OBS could not return the last replay path".to_owned());
            }
            let mut value = std::ptr::null();
            if !unsafe { (self.api.calldata_get_string)(calldata, key.as_ptr(), &mut value) }
                || value.is_null()
            {
                return Err("OBS returned an empty replay path".to_owned());
            }
            let path = unsafe { CStr::from_ptr(value) }
                .to_string_lossy()
                .into_owned();
            if path.trim().is_empty() {
                return Err("OBS returned an empty replay path".to_owned());
            }
            Ok(PathBuf::from(path))
        })();
        unsafe { calldata_destroy(calldata) };
        result
    }

    fn restart_after_save(&mut self) -> Result<(), String> {
        if unsafe { (self.api.output_active)(self.output) } {
            unsafe { (self.api.output_stop)(self.output) };
            if !wait_for_output_stop(&self.api, self.output, Duration::from_secs(30)) {
                unsafe { (self.api.output_force_stop)(self.output) };
                if !wait_for_output_stop(&self.api, self.output, Duration::from_secs(5)) {
                    return Err("OBS replay buffer did not stop before its reset".to_owned());
                }
            }
        }
        self.start()
    }

    fn stop(&mut self) -> Result<(), String> {
        if !self.output.is_null() && unsafe { (self.api.output_active)(self.output) } {
            unsafe { (self.api.output_stop)(self.output) };
            if !wait_for_output_stop(&self.api, self.output, Duration::from_secs(30)) {
                unsafe { (self.api.output_force_stop)(self.output) };
                if !wait_for_output_stop(&self.api, self.output, Duration::from_secs(5)) {
                    return Err("OBS replay buffer did not stop after a forced stop".to_owned());
                }
            }
        }
        Ok(())
    }

    fn release_handles(&mut self) {
        if !self.signal_handler.is_null() {
            let signal = CString::new("saved").expect("static signal name");
            unsafe {
                (self.api.signal_handler_disconnect)(
                    self.signal_handler,
                    signal.as_ptr(),
                    replay_saved_callback,
                    self.saved_signal_sender.as_mut() as *mut Sender<()> as *mut c_void,
                )
            };
            self.signal_handler = std::ptr::null_mut();
        }
        if self.program_source_set {
            unsafe { (self.api.set_output_source)(0, std::ptr::null_mut()) };
            self.program_source_set = false;
        }
        if !self.output.is_null() {
            unsafe { (self.api.output_release)(self.output) };
            self.output = std::ptr::null_mut();
        }
        if !self.video_encoder.is_null() {
            unsafe { (self.api.encoder_release)(self.video_encoder) };
            self.video_encoder = std::ptr::null_mut();
        }
        if !self.audio_encoder.is_null() {
            unsafe { (self.api.encoder_release)(self.audio_encoder) };
            self.audio_encoder = std::ptr::null_mut();
        }
        if !self.scene.is_null() {
            unsafe { (self.api.scene_release)(self.scene) };
            self.scene = std::ptr::null_mut();
        }
    }
}

impl Drop for ObsReplayBuffer {
    fn drop(&mut self) {
        let _ = self.stop();
        self.release_handles();
    }
}

impl ObsRecording {
    fn new(api: ObsApi, request: &ManualSessionRequest) -> Self {
        Self {
            api,
            scene: std::ptr::null_mut(),
            video_encoder: std::ptr::null_mut(),
            audio_encoder: std::ptr::null_mut(),
            output: std::ptr::null_mut(),
            program_source_set: false,
            output_path: request.output_path.clone(),
            metadata_directory: request.metadata_directory.clone(),
            created_at_unix_seconds: request.created_at_unix_seconds,
            started_at: Instant::now(),
        }
    }

    fn stop(&mut self) -> Result<Duration, String> {
        if !self.output.is_null() && unsafe { (self.api.output_active)(self.output) } {
            unsafe { (self.api.output_stop)(self.output) };
            if !self.wait_until_stopped(Duration::from_secs(30)) {
                unsafe { (self.api.output_force_stop)(self.output) };
                if !self.wait_until_stopped(Duration::from_secs(5)) {
                    return Err("OBS output did not stop after a forced stop".to_owned());
                }
            }
        }
        let elapsed = self.started_at.elapsed();
        self.release_handles();
        Ok(elapsed)
    }

    fn wait_until_stopped(&self, timeout: Duration) -> bool {
        let started = Instant::now();
        while started.elapsed() < timeout {
            if !unsafe { (self.api.output_active)(self.output) } {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        !unsafe { (self.api.output_active)(self.output) }
    }

    fn release_handles(&mut self) {
        if self.program_source_set {
            unsafe { (self.api.set_output_source)(0, std::ptr::null_mut()) };
            self.program_source_set = false;
        }
        if !self.output.is_null() {
            unsafe { (self.api.output_release)(self.output) };
            self.output = std::ptr::null_mut();
        }
        if !self.video_encoder.is_null() {
            unsafe { (self.api.encoder_release)(self.video_encoder) };
            self.video_encoder = std::ptr::null_mut();
        }
        if !self.audio_encoder.is_null() {
            unsafe { (self.api.encoder_release)(self.audio_encoder) };
            self.audio_encoder = std::ptr::null_mut();
        }
        if !self.scene.is_null() {
            unsafe { (self.api.scene_release)(self.scene) };
            self.scene = std::ptr::null_mut();
        }
    }
}

impl Drop for ObsRecording {
    fn drop(&mut self) {
        if !self.output.is_null() && unsafe { (self.api.output_active)(self.output) } {
            unsafe { (self.api.output_stop)(self.output) };
            if !self.wait_until_stopped(Duration::from_secs(30)) {
                unsafe { (self.api.output_force_stop)(self.output) };
                let _ = self.wait_until_stopped(Duration::from_secs(5));
            }
        }
        self.release_handles();
    }
}

struct ObsRuntime {
    _library: Library,
    api: ObsApi,
    shutdown: Shutdown,
    reset_video: ResetVideo,
    reset_audio: ResetAudio,
    set_video_levels: SetVideoLevels,
    load_all_modules: LoadAllModules,
    post_load_modules: PostLoadModules,
    version: String,
    modules_loaded: bool,
    recording: Option<ObsRecording>,
    replay_buffer: Option<ObsReplayBuffer>,
    #[cfg(windows)]
    com_initialized: bool,
}

impl ObsRuntime {
    fn initialize() -> Result<Self, String> {
        let paths = resolve_runtime_paths()?;
        let library = unsafe { Library::new(&paths.library) }
            .map_err(|error| format!("could not load {}: {error}", paths.library.display()))?;
        let api = unsafe { ObsApi::load(&library)? };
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
            api,
            shutdown,
            reset_video,
            reset_audio,
            set_video_levels,
            load_all_modules,
            post_load_modules,
            version,
            modules_loaded: false,
            recording: None,
            replay_buffer: None,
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

    fn start_manual_session(&mut self, request: ManualSessionRequest) -> Result<PathBuf, String> {
        if self.replay_buffer.is_some() {
            return Err("stop the replay buffer before starting a session recording".to_owned());
        }
        if self.recording.is_some() {
            return Err("a native session recording is already active".to_owned());
        }
        if !self.modules_loaded {
            self.load_modules();
        }
        let target = request.capture_target.clone();
        if let Some(parent) = request.output_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not create session folder: {error}"))?;
        }
        std::fs::create_dir_all(&request.metadata_directory)
            .map_err(|error| format!("could not create session metadata folder: {error}"))?;

        let graphics_module = CString::new(graphics_module_name())
            .map_err(|_| "OBS graphics module contains a NUL byte".to_owned())?;
        let mut video = recording_video_info(&graphics_module, request.video);
        let reset_result = unsafe { (self.reset_video)(&mut video) };
        if reset_result != 0 {
            return Err(format!(
                "obs_reset_video failed with status {reset_result} for {}x{} at {} FPS",
                request.video.output_width, request.video.output_height, request.video.frame_rate
            ));
        }
        unsafe { (self.set_video_levels)(SDR_WHITE_LEVEL, HDR_NOMINAL_PEAK_LEVEL) };

        let mut recording = ObsRecording::new(self.api, &request);
        let capture_settings = ObsDataHandle::new(&self.api)?;
        capture_settings.set_string(&self.api, "monitor_id", &target.device_id)?;
        capture_settings.set_int(&self.api, "monitor", target.index.into())?;
        capture_settings.set_bool(&self.api, "capture_cursor", true)?;
        capture_settings.set_int(&self.api, "method", 0)?;
        let capture_id = CString::new("monitor_capture").expect("static source ID");
        let capture_name = CString::new("Segra Display Capture").expect("static source name");
        let capture = unsafe {
            (self.api.source_create)(
                capture_id.as_ptr(),
                capture_name.as_ptr(),
                capture_settings.raw,
                std::ptr::null_mut(),
            )
        };
        if capture.is_null() {
            return Err("OBS could not create the primary display capture source".to_owned());
        }

        let scene_name = CString::new("Segra Session").expect("static scene name");
        recording.scene = unsafe { (self.api.scene_create)(scene_name.as_ptr()) };
        if recording.scene.is_null() {
            unsafe { (self.api.source_release)(capture) };
            return Err("OBS could not create the recording scene".to_owned());
        }
        let scene_item = unsafe { (self.api.scene_add)(recording.scene, capture) };
        unsafe { (self.api.source_release)(capture) };
        if scene_item.is_null() {
            return Err("OBS could not add display capture to the recording scene".to_owned());
        }
        let audio_source = self.create_default_desktop_audio_source();
        if !audio_source.is_null() {
            let audio_item = unsafe { (self.api.scene_add)(recording.scene, audio_source) };
            unsafe { (self.api.source_release)(audio_source) };
            if audio_item.is_null() {
                return Err("OBS could not add desktop audio to the recording scene".to_owned());
            }
        }
        let scene_source = unsafe { (self.api.scene_get_source)(recording.scene) };
        if scene_source.is_null() {
            return Err("OBS recording scene did not expose a source".to_owned());
        }
        unsafe { (self.api.set_output_source)(0, scene_source) };
        recording.program_source_set = true;

        let video_settings = ObsDataHandle::new(&self.api)?;
        configure_x264_settings(&self.api, &video_settings, &request)?;
        let x264_id = CString::new("obs_x264").expect("static encoder ID");
        let video_name = CString::new("Segra Session Video").expect("static encoder name");
        recording.video_encoder = unsafe {
            (self.api.video_encoder_create)(
                x264_id.as_ptr(),
                video_name.as_ptr(),
                video_settings.raw,
                std::ptr::null_mut(),
            )
        };
        if recording.video_encoder.is_null() {
            return Err("OBS could not create its x264 video encoder".to_owned());
        }
        let video_context = unsafe { (self.api.get_video)() };
        if video_context.is_null() {
            return Err("OBS did not expose its video context after reset".to_owned());
        }
        unsafe { (self.api.encoder_set_video)(recording.video_encoder, video_context) };

        let audio_settings = ObsDataHandle::new(&self.api)?;
        audio_settings.set_int(&self.api, "bitrate", 128)?;
        let aac_id = CString::new("ffmpeg_aac").expect("static encoder ID");
        let audio_name = CString::new("Segra Session Audio").expect("static encoder name");
        recording.audio_encoder = unsafe {
            (self.api.audio_encoder_create)(
                aac_id.as_ptr(),
                audio_name.as_ptr(),
                audio_settings.raw,
                0,
                std::ptr::null_mut(),
            )
        };
        if recording.audio_encoder.is_null() {
            return Err("OBS could not create its AAC audio encoder".to_owned());
        }
        let audio_context = unsafe { (self.api.get_audio)() };
        if audio_context.is_null() {
            return Err("OBS did not expose its audio context".to_owned());
        }
        unsafe { (self.api.encoder_set_audio)(recording.audio_encoder, audio_context) };

        let output_settings = ObsDataHandle::new(&self.api)?;
        let path = request.output_path.to_string_lossy();
        output_settings.set_string(&self.api, "path", &path)?;
        output_settings.set_int(&self.api, "tracks", 1)?;
        let output_id = CString::new("ffmpeg_muxer").expect("static output ID");
        let output_name = CString::new("simple_output").expect("static output name");
        recording.output = unsafe {
            (self.api.output_create)(
                output_id.as_ptr(),
                output_name.as_ptr(),
                output_settings.raw,
                std::ptr::null_mut(),
            )
        };
        if recording.output.is_null() {
            return Err("OBS could not create the MP4 recording output".to_owned());
        }
        unsafe {
            (self.api.output_set_video_encoder)(recording.output, recording.video_encoder);
            (self.api.output_set_audio_encoder)(recording.output, recording.audio_encoder, 0);
        }
        if !unsafe { (self.api.output_start)(recording.output) } {
            return Err(output_error(&self.api, recording.output));
        }

        let output_path = request.output_path;
        self.recording = Some(recording);
        Ok(output_path)
    }

    fn create_default_desktop_audio_source(&self) -> *mut c_void {
        let Ok(settings) = ObsDataHandle::new(&self.api) else {
            return std::ptr::null_mut();
        };
        if settings
            .set_string(&self.api, "device_id", "default")
            .is_err()
            || settings
                .set_bool(&self.api, "use_device_timing", false)
                .is_err()
        {
            return std::ptr::null_mut();
        }
        let source_id = CString::new("wasapi_output_capture").expect("static source ID");
        let source_name = CString::new("Segra Desktop Audio").expect("static source name");
        unsafe {
            (self.api.source_create)(
                source_id.as_ptr(),
                source_name.as_ptr(),
                settings.raw,
                std::ptr::null_mut(),
            )
        }
    }

    fn stop_manual_session(&mut self) -> Result<Option<PathBuf>, String> {
        let Some(mut recording) = self.recording.take() else {
            return Ok(None);
        };
        let duration = match recording.stop() {
            Ok(duration) => duration,
            Err(error) => {
                self.recording = Some(recording);
                return Err(error);
            }
        };
        let path = recording.output_path.clone();
        write_session_metadata(&recording, duration)?;
        drop(recording);
        self.configure_idle_canvas()?;
        Ok(Some(path))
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

    fn start_replay_buffer(&mut self, request: ManualSessionRequest) -> Result<PathBuf, String> {
        if self.recording.is_some() {
            return Err("stop the session recording before starting a replay buffer".to_owned());
        }
        if self.replay_buffer.is_some() {
            return Err("a native replay buffer is already active".to_owned());
        }
        if !self.modules_loaded {
            self.load_modules();
        }
        std::fs::create_dir_all(&request.replay_buffer_directory)
            .map_err(|error| format!("could not create replay buffer folder: {error}"))?;
        std::fs::create_dir_all(&request.replay_metadata_directory)
            .map_err(|error| format!("could not create replay metadata folder: {error}"))?;

        let graphics_module = CString::new(graphics_module_name())
            .map_err(|_| "OBS graphics module contains a NUL byte".to_owned())?;
        let mut video = recording_video_info(&graphics_module, request.video);
        let reset_result = unsafe { (self.reset_video)(&mut video) };
        if reset_result != 0 {
            return Err(format!(
                "obs_reset_video failed with status {reset_result} for {}x{} at {} FPS",
                request.video.output_width, request.video.output_height, request.video.frame_rate
            ));
        }
        unsafe { (self.set_video_levels)(SDR_WHITE_LEVEL, HDR_NOMINAL_PEAK_LEVEL) };

        let target = request.capture_target.clone();
        let mut buffer = ObsReplayBuffer::new(self.api, &request);
        let capture_settings = ObsDataHandle::new(&self.api)?;
        capture_settings.set_string(&self.api, "monitor_id", &target.device_id)?;
        capture_settings.set_int(&self.api, "monitor", target.index.into())?;
        capture_settings.set_bool(&self.api, "capture_cursor", true)?;
        capture_settings.set_int(&self.api, "method", 0)?;
        let capture_id = CString::new("monitor_capture").expect("static source ID");
        let capture_name =
            CString::new("Segra Replay Display Capture").expect("static source name");
        let capture = unsafe {
            (self.api.source_create)(
                capture_id.as_ptr(),
                capture_name.as_ptr(),
                capture_settings.raw,
                std::ptr::null_mut(),
            )
        };
        if capture.is_null() {
            return Err("OBS could not create the primary display capture source".to_owned());
        }
        let scene_name = CString::new("Segra Replay Buffer").expect("static scene name");
        buffer.scene = unsafe { (self.api.scene_create)(scene_name.as_ptr()) };
        if buffer.scene.is_null() {
            unsafe { (self.api.source_release)(capture) };
            return Err("OBS could not create the replay-buffer scene".to_owned());
        }
        let scene_item = unsafe { (self.api.scene_add)(buffer.scene, capture) };
        unsafe { (self.api.source_release)(capture) };
        if scene_item.is_null() {
            return Err("OBS could not add display capture to the replay-buffer scene".to_owned());
        }
        let audio_source = self.create_default_desktop_audio_source();
        if !audio_source.is_null() {
            let audio_item = unsafe { (self.api.scene_add)(buffer.scene, audio_source) };
            unsafe { (self.api.source_release)(audio_source) };
            if audio_item.is_null() {
                return Err("OBS could not add desktop audio to the replay-buffer scene".to_owned());
            }
        }
        let scene_source = unsafe { (self.api.scene_get_source)(buffer.scene) };
        if scene_source.is_null() {
            return Err("OBS replay-buffer scene did not expose a source".to_owned());
        }
        unsafe { (self.api.set_output_source)(0, scene_source) };
        buffer.program_source_set = true;

        let video_settings = ObsDataHandle::new(&self.api)?;
        configure_x264_settings(&self.api, &video_settings, &request)?;
        let x264_id = CString::new("obs_x264").expect("static encoder ID");
        let video_name = CString::new("Segra Replay Video").expect("static encoder name");
        buffer.video_encoder = unsafe {
            (self.api.video_encoder_create)(
                x264_id.as_ptr(),
                video_name.as_ptr(),
                video_settings.raw,
                std::ptr::null_mut(),
            )
        };
        if buffer.video_encoder.is_null() {
            return Err("OBS could not create its x264 replay encoder".to_owned());
        }
        let video_context = unsafe { (self.api.get_video)() };
        if video_context.is_null() {
            return Err("OBS did not expose its replay video context after reset".to_owned());
        }
        unsafe { (self.api.encoder_set_video)(buffer.video_encoder, video_context) };

        let audio_settings = ObsDataHandle::new(&self.api)?;
        audio_settings.set_int(&self.api, "bitrate", 128)?;
        let aac_id = CString::new("ffmpeg_aac").expect("static encoder ID");
        let audio_name = CString::new("Segra Replay Audio").expect("static encoder name");
        buffer.audio_encoder = unsafe {
            (self.api.audio_encoder_create)(
                aac_id.as_ptr(),
                audio_name.as_ptr(),
                audio_settings.raw,
                0,
                std::ptr::null_mut(),
            )
        };
        if buffer.audio_encoder.is_null() {
            return Err("OBS could not create its AAC replay encoder".to_owned());
        }
        let audio_context = unsafe { (self.api.get_audio)() };
        if audio_context.is_null() {
            return Err("OBS did not expose its replay audio context".to_owned());
        }
        unsafe { (self.api.encoder_set_audio)(buffer.audio_encoder, audio_context) };

        let output_settings = ObsDataHandle::new(&self.api)?;
        output_settings.set_int(
            &self.api,
            "max_time_sec",
            request.replay_buffer_duration_seconds,
        )?;
        output_settings.set_int(&self.api, "max_size_mb", request.replay_buffer_max_size_mb)?;
        output_settings.set_string(
            &self.api,
            "directory",
            &request.replay_buffer_directory.to_string_lossy(),
        )?;
        output_settings.set_string(&self.api, "format", "%CCYY-%MM-%DD_%hh-%mm-%ss")?;
        output_settings.set_string(&self.api, "extension", "mp4")?;
        output_settings.set_int(&self.api, "tracks", 1)?;
        let output_id = CString::new("replay_buffer").expect("static output ID");
        let output_name = CString::new("replay_buffer_output").expect("static output name");
        buffer.output = unsafe {
            (self.api.output_create)(
                output_id.as_ptr(),
                output_name.as_ptr(),
                output_settings.raw,
                std::ptr::null_mut(),
            )
        };
        if buffer.output.is_null() {
            return Err("OBS could not create its replay-buffer output".to_owned());
        }
        unsafe {
            (self.api.output_set_video_encoder)(buffer.output, buffer.video_encoder);
            (self.api.output_set_audio_encoder)(buffer.output, buffer.audio_encoder, 0);
        }
        buffer.connect_saved_signal()?;
        buffer.start()?;
        let directory = buffer.directory.clone();
        self.replay_buffer = Some(buffer);
        Ok(directory)
    }

    fn save_replay_buffer(&mut self) -> Result<PathBuf, String> {
        let buffer = self
            .replay_buffer
            .as_mut()
            .ok_or_else(|| "no native replay buffer is active".to_owned())?;
        buffer.save()
    }

    fn stop_replay_buffer(&mut self) -> Result<(), String> {
        let Some(mut buffer) = self.replay_buffer.take() else {
            return Ok(());
        };
        if let Err(error) = buffer.stop() {
            self.replay_buffer = Some(buffer);
            return Err(error);
        }
        buffer.release_handles();
        self.configure_idle_canvas()
    }
}

fn configure_x264_settings(
    api: &ObsApi,
    settings: &ObsDataHandle,
    request: &ManualSessionRequest,
) -> Result<(), String> {
    settings.set_int(api, "keyint_sec", 1)?;
    settings.set_bool(api, "use_bufsize", true)?;
    settings.set_string(api, "preset", "veryfast")?;
    settings.set_string(api, "profile", "high")?;
    let rate_control = if request.rate_control == "CQP" {
        "CRF"
    } else {
        request.rate_control.as_str()
    };
    settings.set_string(api, "rate_control", rate_control)?;
    match request.rate_control.as_str() {
        "CBR" => {
            settings.set_int(api, "bitrate", request.bitrate_kbps)?;
            settings.set_int(api, "buffer_size", request.bitrate_kbps)?;
        }
        "VBR" => {
            let max_bitrate = request.max_bitrate_kbps.max(request.min_bitrate_kbps);
            settings.set_int(api, "bitrate", request.min_bitrate_kbps.min(max_bitrate))?;
            settings.set_int(api, "buffer_size", max_bitrate)?;
        }
        "CRF" => settings.set_int(api, "crf", request.crf)?,
        "CQP" => settings.set_int(api, "crf", request.cq_level)?,
        _ => unreachable!("manual request normalizes encoder rate control"),
    }
    Ok(())
}

fn output_error(api: &ObsApi, output: *mut c_void) -> String {
    let error = unsafe { (api.output_get_last_error)(output) };
    if error.is_null() {
        "OBS failed to start the MP4 recording output".to_owned()
    } else {
        let message = unsafe { CStr::from_ptr(error) }.to_string_lossy();
        if message.is_empty() {
            "OBS failed to start the MP4 recording output".to_owned()
        } else {
            format!("OBS failed to start recording: {message}")
        }
    }
}

fn wait_for_output_stop(api: &ObsApi, output: *mut c_void, timeout: Duration) -> bool {
    let started = Instant::now();
    while started.elapsed() < timeout {
        if !unsafe { (api.output_active)(output) } {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    !unsafe { (api.output_active)(output) }
}

#[derive(Clone, Copy)]
struct Mp4Box {
    kind: [u8; 4],
    payload_start: u64,
    end: u64,
}

fn child_mp4_box(
    file: &mut std::fs::File,
    start: u64,
    end: u64,
    wanted: [u8; 4],
) -> std::io::Result<Option<Mp4Box>> {
    let mut offset = start;
    while offset.saturating_add(8) <= end {
        file.seek(SeekFrom::Start(offset))?;
        let mut header = [0; 16];
        file.read_exact(&mut header[..8])?;
        let short_size = u32::from_be_bytes(header[..4].try_into().expect("4-byte size"));
        let kind: [u8; 4] = header[4..8].try_into().expect("4-byte box type");
        let (header_size, box_size) = if short_size == 1 {
            file.read_exact(&mut header[8..16])?;
            (
                16_u64,
                u64::from_be_bytes(header[8..16].try_into().expect("8-byte size")),
            )
        } else if short_size == 0 {
            (8, end - offset)
        } else {
            (8, u64::from(short_size))
        };
        if box_size < header_size || box_size > end.saturating_sub(offset) {
            return Ok(None);
        }
        let item = Mp4Box {
            kind,
            payload_start: offset + header_size,
            end: offset + box_size,
        };
        if item.kind == wanted {
            return Ok(Some(item));
        }
        offset += box_size;
    }
    Ok(None)
}

fn mp4_duration(path: &Path) -> Option<Duration> {
    let mut file = std::fs::File::open(path).ok()?;
    let file_end = file.metadata().ok()?.len();
    let moov = child_mp4_box(&mut file, 0, file_end, *b"moov").ok()??;
    if let Some(mvhd) = child_mp4_box(&mut file, moov.payload_start, moov.end, *b"mvhd").ok()?
        && let Some(duration) = mp4_header_duration(&mut file, mvhd)
    {
        return Some(duration);
    }
    let mut cursor = moov.payload_start;
    while let Some(track) = child_mp4_box(&mut file, cursor, moov.end, *b"trak").ok()? {
        if let Some(media) =
            child_mp4_box(&mut file, track.payload_start, track.end, *b"mdia").ok()?
            && let Some(mdhd) =
                child_mp4_box(&mut file, media.payload_start, media.end, *b"mdhd").ok()?
            && let Some(duration) = mp4_header_duration(&mut file, mdhd)
        {
            return Some(duration);
        }
        cursor = track.end;
    }
    None
}

fn mp4_header_duration(file: &mut std::fs::File, item: Mp4Box) -> Option<Duration> {
    let mut header = [0; 32];
    let length = usize::try_from(item.end.checked_sub(item.payload_start)?)
        .ok()?
        .min(header.len());
    if length < 20 {
        return None;
    }
    file.seek(SeekFrom::Start(item.payload_start)).ok()?;
    file.read_exact(&mut header[..length]).ok()?;
    let (timescale, ticks) = match header[0] {
        0 => (
            u32::from_be_bytes(header[12..16].try_into().ok()?) as u64,
            u32::from_be_bytes(header[16..20].try_into().ok()?) as u64,
        ),
        1 if length >= 32 => (
            u32::from_be_bytes(header[20..24].try_into().ok()?) as u64,
            u64::from_be_bytes(header[24..32].try_into().ok()?),
        ),
        _ => return None,
    };
    if timescale == 0 || ticks == 0 || ticks == u32::MAX as u64 || ticks == u64::MAX {
        return None;
    }
    let nanos = ticks.checked_mul(1_000_000_000)?.checked_div(timescale)?;
    Some(Duration::from_nanos(nanos))
}

fn write_replay_metadata(buffer: &ObsReplayBuffer, path: &Path) -> Result<(), String> {
    let file_name = path
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "replay file name is not valid Unicode".to_owned())?;
    let size = std::fs::metadata(path)
        .map_err(|error| format!("could not read the replay file size: {error}"))?
        .len();
    let duration = mp4_duration(path).unwrap_or_else(|| {
        buffer.started_at.elapsed().min(Duration::from_secs(
            buffer.max_duration_seconds.max(0) as u64
        ))
    });
    let created_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is before the Unix epoch: {error}"))?
        .as_secs();
    let metadata = replay_metadata_value(file_name, path, created_at, duration, size);
    std::fs::create_dir_all(&buffer.metadata_directory)
        .map_err(|error| format!("could not create replay metadata folder: {error}"))?;
    let metadata_path = buffer.metadata_directory.join(format!("{file_name}.json"));
    let bytes = serde_json::to_vec_pretty(&metadata)
        .map_err(|error| format!("could not encode replay metadata: {error}"))?;
    std::fs::write(&metadata_path, bytes)
        .map_err(|error| format!("could not save replay metadata: {error}"))
}

fn replay_metadata_value(
    file_name: &str,
    file_path: &Path,
    created_at_unix_seconds: u64,
    duration: Duration,
    size: u64,
) -> serde_json::Value {
    let size_kb = size / 1024;
    let size_mb = size as f64 / (1024.0 * 1024.0);
    let display_size = if size_mb > 1000.0 {
        format!("{:.2} GB", size_mb / 1024.0)
    } else {
        format!("{size_mb:.2} MB")
    };
    let hours = duration.as_secs() / 3600;
    let minutes = duration.as_secs() / 60 % 60;
    let seconds = duration.as_secs() % 60;
    let fraction = duration.subsec_nanos() / 100;
    serde_json::json!({
        "Id": file_name,
        "Type": "Buffer",
        "Title": "Manual Replay",
        "Game": "Desktop",
        "Bookmarks": [],
        "FileName": file_name,
        "FilePath": file_path.to_string_lossy(),
        "FileSize": display_size,
        "FileSizeKb": size_kb,
        "Duration": format!("{hours:02}:{minutes:02}:{seconds:02}.{fraction:07}"),
        "CreatedAt": rfc3339_timestamp(created_at_unix_seconds),
        "AudioTrackNames": ["Full Mix"],
        "AudioTrackTypes": ["mix"],
        "IsImported": false,
        "Compressed": false
    })
}

fn write_session_metadata(recording: &ObsRecording, duration: Duration) -> Result<(), String> {
    if !recording.output_path.is_file() {
        return Err(format!(
            "OBS stopped without creating the recording file {}",
            recording.output_path.display()
        ));
    }
    let file_name = recording
        .output_path
        .file_stem()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "recording file name is not valid Unicode".to_owned())?;
    let id = file_name.to_owned();
    let size = std::fs::metadata(&recording.output_path)
        .map_err(|error| format!("could not read the recorded file size: {error}"))?
        .len();
    let metadata = session_metadata_value(
        file_name,
        &recording.output_path,
        recording.created_at_unix_seconds,
        duration,
        size,
    );
    std::fs::create_dir_all(&recording.metadata_directory)
        .map_err(|error| format!("could not create session metadata folder: {error}"))?;
    let metadata_path = recording.metadata_directory.join(format!("{id}.json"));
    let bytes = serde_json::to_vec_pretty(&metadata)
        .map_err(|error| format!("could not encode session metadata: {error}"))?;
    std::fs::write(&metadata_path, bytes)
        .map_err(|error| format!("could not save session metadata: {error}"))
}

fn session_metadata_value(
    file_name: &str,
    file_path: &Path,
    created_at_unix_seconds: u64,
    duration: Duration,
    size: u64,
) -> serde_json::Value {
    let size_kb = size / 1024;
    let size_mb = size as f64 / (1024.0 * 1024.0);
    let display_size = if size_mb > 1000.0 {
        format!("{:.2} GB", size_mb / 1024.0)
    } else {
        format!("{size_mb:.2} MB")
    };
    let hours = duration.as_secs() / 3600;
    let minutes = duration.as_secs() / 60 % 60;
    let seconds = duration.as_secs() % 60;
    let fraction = duration.subsec_nanos() / 100;
    serde_json::json!({
        "Id": file_name,
        "Type": "Session",
        "Title": "Manual Recording",
        "Game": "Desktop",
        "Bookmarks": [],
        "FileName": file_name,
        "FilePath": file_path.to_string_lossy(),
        "FileSize": display_size,
        "FileSizeKb": size_kb,
        "Duration": format!("{hours:02}:{minutes:02}:{seconds:02}.{fraction:07}"),
        "CreatedAt": rfc3339_timestamp(created_at_unix_seconds),
        "AudioTrackNames": ["Full Mix"],
        "AudioTrackTypes": ["mix"],
        "IsImported": false,
        "Compressed": false
    })
}

fn rfc3339_timestamp(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let seconds_of_day = unix_seconds % 86_400;
    let shifted_days = days + 719_468;
    let era = if shifted_days >= 0 {
        shifted_days
    } else {
        shifted_days - 146_096
    } / 146_097;
    let day_of_era = shifted_days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let mut year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = month_prime + if month_prime < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    let hour = seconds_of_day / 3_600;
    let minute = seconds_of_day / 60 % 60;
    let second = seconds_of_day % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[derive(Debug, Clone)]
#[cfg_attr(not(windows), allow(dead_code))]
struct DisplayCaptureTarget {
    width: u32,
    height: u32,
    index: u32,
    device_id: String,
}

#[cfg(windows)]
fn primary_display_target() -> Result<DisplayCaptureTarget, String> {
    use windows_sys::Win32::Graphics::Gdi::{
        DEVMODEW, DISPLAY_DEVICE_PRIMARY_DEVICE, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
        EnumDisplayDevicesW, EnumDisplaySettingsW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EDD_GET_DEVICE_INTERFACE_NAME, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
    };

    let mut fallback_adapter = None;
    let mut selected_adapter = None;
    for display_index in 0..256 {
        let mut adapter = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), display_index, &mut adapter, 0) } == 0 {
            break;
        }
        if fallback_adapter.is_none() {
            fallback_adapter = Some((display_index, adapter));
        }
        if adapter.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0 {
            selected_adapter = Some((display_index, adapter));
            break;
        }
    }
    let (adapter_index, adapter) = selected_adapter
        .or(fallback_adapter)
        .ok_or_else(|| "Windows did not report a primary display device".to_owned())?;

    let mut monitor = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let monitor_found = unsafe {
        EnumDisplayDevicesW(
            adapter.DeviceName.as_ptr(),
            0,
            &mut monitor,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    } != 0;
    let device_id = if monitor_found {
        utf16_string(&monitor.DeviceID)
    } else {
        utf16_string(&adapter.DeviceName)
    };
    if device_id.is_empty() {
        return Err("Windows returned an empty monitor identifier".to_owned());
    }

    let mut mode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    let mode_found = unsafe {
        EnumDisplaySettingsW(
            adapter.DeviceName.as_ptr(),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
    } != 0;
    let (width, height) = if mode_found && mode.dmPelsWidth > 0 && mode.dmPelsHeight > 0 {
        (mode.dmPelsWidth, mode.dmPelsHeight)
    } else {
        let width = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(4) as u32;
        let height = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(4) as u32;
        (width, height)
    };
    Ok(DisplayCaptureTarget {
        width,
        height,
        index: adapter_index,
        device_id,
    })
}

#[cfg(not(windows))]
#[allow(dead_code)]
fn primary_display_target() -> Result<DisplayCaptureTarget, String> {
    Err("native monitor capture is currently implemented for Windows only".to_owned())
}

#[cfg(windows)]
fn utf16_string(value: &[u16]) -> String {
    let end = value
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(value.len());
    String::from_utf16_lossy(&value[..end])
}

#[cfg(windows)]
fn default_content_folder() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .map(|profile| profile.join("Videos").join("Segra"))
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
        drop(self.replay_buffer.take());
        drop(self.recording.take());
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
        #[cfg(windows)]
        assert!(
            status
                .message()
                .contains("Windows manual sessions and replay-buffer capture are available")
        );
        #[cfg(not(windows))]
        assert!(
            status
                .message()
                .contains("Windows manual sessions are available")
        );
    }

    #[test]
    fn manual_session_can_restart_after_a_saved_session() {
        let ready = ObsRuntimeStatus::CanvasReady {
            version: "32.2.2-segra".to_owned(),
        };
        let saved = ObsRuntimeStatus::SessionSaved {
            version: "32.2.2-segra".to_owned(),
            path: PathBuf::from("session.mp4"),
        };
        let active = ObsRuntimeStatus::Recording {
            version: "32.2.2-segra".to_owned(),
            path: PathBuf::from("session.mp4"),
        };
        assert!(can_start_manual_session(&ready));
        assert!(can_start_manual_session(&saved));
        assert!(!can_start_manual_session(&active));
    }

    #[test]
    fn replay_buffer_status_allows_saves_while_running_and_stopping() {
        let ready = ObsRuntimeStatus::CanvasReady {
            version: "32.2.2-segra".to_owned(),
        };
        let active = ObsRuntimeStatus::ReplayBuffering {
            version: "32.2.2-segra".to_owned(),
            directory: PathBuf::from("buffers"),
        };
        let saved = ObsRuntimeStatus::ReplayBufferSaved {
            version: "32.2.2-segra".to_owned(),
            path: PathBuf::from("buffers/replay.mp4"),
            directory: PathBuf::from("buffers"),
        };
        assert!(can_start_replay_buffer(&ready));
        assert!(!can_start_replay_buffer(&active));
        assert!(can_save_replay_buffer(&active));
        assert!(can_save_replay_buffer(&saved));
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
    fn recording_video_resolution_matches_segra_caps_and_stretch_rule() {
        let four_k = RecordingVideoConfig::for_display(3840, 2160, "1440p", 60, false);
        assert_eq!((four_k.base_width, four_k.base_height), (3840, 2160));
        assert_eq!((four_k.output_width, four_k.output_height), (2560, 1440));
        assert_eq!(four_k.frame_rate, 60);

        let stretched = RecordingVideoConfig::for_display(1600, 1200, "1080p", 60, true);
        assert_eq!(
            (stretched.output_width, stretched.output_height),
            (1920, 1080)
        );
        assert_eq!(
            RecordingVideoConfig::for_display(1920, 1080, "unknown", 999, false).frame_rate,
            240
        );
    }

    #[test]
    fn metadata_timestamp_uses_rfc3339_utc() {
        assert_eq!(rfc3339_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_timestamp(1_735_689_600), "2025-01-01T00:00:00Z");
    }

    #[test]
    fn session_metadata_keeps_segra_content_fields() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let video_path = directory.path().join("segra-123.mp4");
        let metadata = session_metadata_value(
            "segra-123",
            &video_path,
            0,
            Duration::from_millis(1_234),
            1_048_576,
        );
        assert_eq!(metadata["Id"], "segra-123");
        assert_eq!(metadata["Type"], "Session");
        assert_eq!(metadata["FileName"], "segra-123");
        assert_eq!(metadata["FilePath"], video_path.to_string_lossy().as_ref());
        assert_eq!(metadata["Duration"], "00:00:01.2340000");
        assert_eq!(metadata["CreatedAt"], "1970-01-01T00:00:00Z");
        assert_eq!(metadata["AudioTrackNames"][0], "Full Mix");
    }

    #[test]
    fn replay_metadata_keeps_segra_content_fields() {
        let path = PathBuf::from("Replay Buffers/replay-123.mp4");
        let metadata = replay_metadata_value(
            "replay-123",
            &path,
            0,
            Duration::from_millis(1_234),
            1_048_576,
        );
        assert_eq!(metadata["Id"], "replay-123");
        assert_eq!(metadata["Type"], "Buffer");
        assert_eq!(metadata["FileName"], "replay-123");
        assert_eq!(metadata["FilePath"], path.to_string_lossy().as_ref());
        assert_eq!(metadata["Duration"], "00:00:01.2340000");
        assert_eq!(metadata["CreatedAt"], "1970-01-01T00:00:00Z");
        assert_eq!(metadata["AudioTrackNames"][0], "Full Mix");
    }

    #[test]
    fn mp4_reader_uses_movie_header_duration() {
        fn make_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let size = u32::try_from(payload.len() + 8).expect("test MP4 box size fits u32");
            [size.to_be_bytes().as_slice(), kind.as_slice(), payload].concat()
        }

        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("sample.mp4");
        let mut movie_header = vec![0; 20];
        movie_header[12..16].copy_from_slice(&1000_u32.to_be_bytes());
        movie_header[16..20].copy_from_slice(&12_345_u32.to_be_bytes());
        let movie = make_box(b"moov", &make_box(b"mvhd", &movie_header));
        std::fs::write(&path, movie).expect("write test MP4");
        assert_eq!(mp4_duration(&path), Some(Duration::from_millis(12_345)));
    }

    #[test]
    fn mp4_reader_uses_version_one_movie_header_duration() {
        fn make_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let size = u32::try_from(payload.len() + 8).expect("test MP4 box size fits u32");
            [size.to_be_bytes().as_slice(), kind.as_slice(), payload].concat()
        }

        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("sample-v1.mp4");
        let mut movie_header = vec![0; 32];
        movie_header[0] = 1;
        movie_header[20..24].copy_from_slice(&90_000_u32.to_be_bytes());
        movie_header[24..32].copy_from_slice(&135_000_u64.to_be_bytes());
        let movie = make_box(b"moov", &make_box(b"mvhd", &movie_header));
        std::fs::write(&path, movie).expect("write test MP4");
        assert_eq!(mp4_duration(&path), Some(Duration::from_millis(1_500)));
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
