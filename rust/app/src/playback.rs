//! Runtime-loaded libmpv preview and synchronized multi-track audio mix.
//!
//! This first playback slice deliberately uses libmpv's audio output with a
//! null video output. The native window's video render interop remains a
//! separate gate, so builds do not require libmpv development headers.

use eframe::egui;
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct AudioMixTrack {
    pub id: u32,
    pub volume: f32,
    pub muted: bool,
}

impl AudioMixTrack {
    pub const fn new(id: u32) -> Self {
        Self {
            id,
            volume: 1.0,
            muted: false,
        }
    }
}

/// Makes mpv's `lavfi-complex` graph for Segra's synchronized audio lanes.
/// Volumes are linear gains; values are kept finite and within 0..=2.
pub fn audio_mix_graph(tracks: &[AudioMixTrack]) -> Result<String, PlaybackError> {
    if tracks.is_empty() {
        return Err(PlaybackError::InvalidMix(
            "select at least one audio track".to_owned(),
        ));
    }
    let mut ids = Vec::with_capacity(tracks.len());
    for track in tracks {
        if track.id == 0 || ids.contains(&track.id) {
            return Err(PlaybackError::InvalidMix(
                "audio track IDs must be unique positive integers".to_owned(),
            ));
        }
        ids.push(track.id);
    }

    let mut filters = Vec::with_capacity(tracks.len() + usize::from(tracks.len() > 1));
    for track in tracks {
        if !track.volume.is_finite() {
            return Err(PlaybackError::InvalidMix(
                "audio track volume must be finite".to_owned(),
            ));
        }
        let gain = if track.muted {
            0.0
        } else {
            track.volume.clamp(0.0, 2.0)
        };
        if tracks.len() == 1 {
            filters.push(format!("[aid{}]volume={gain:.3}[ao]", track.id));
        } else {
            filters.push(format!(
                "[aid{}]volume={gain:.3}[segra{}]",
                track.id, track.id
            ));
        }
    }
    if tracks.len() > 1 {
        let inputs = tracks
            .iter()
            .map(|track| format!("[segra{}]", track.id))
            .collect::<String>();
        filters.push(format!(
            "{inputs}amix=inputs={}:duration=longest:normalize=0[ao]",
            tracks.len()
        ));
    }
    Ok(filters.join(";"))
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaybackSnapshot {
    pub loaded_file: Option<PathBuf>,
    pub loading: bool,
    pub audio_track_ids: Vec<u32>,
    pub position_seconds: f64,
    pub duration_seconds: f64,
    pub paused: bool,
    pub speed: f64,
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum PlaybackError {
    LibraryNotFound(String),
    MissingSymbol(&'static str),
    UnsupportedApi { major: u32, minor: u32 },
    Mpv(String),
    InvalidMix(String),
}

impl fmt::Display for PlaybackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LibraryNotFound(reason) => write!(
                f,
                "Could not load libmpv. Install the libmpv runtime beside Segra or on the system library path. {reason}"
            ),
            Self::MissingSymbol(symbol) => {
                write!(f, "The installed libmpv is missing {symbol}.")
            }
            Self::UnsupportedApi { major, minor } => write!(
                f,
                "libmpv client API {major}.{minor} is unsupported; Segra requires API 2.x."
            ),
            Self::Mpv(reason) | Self::InvalidMix(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for PlaybackError {}

enum Command {
    Load(PathBuf),
    TogglePause,
    Stop,
    Seek(f64),
    SetSpeed(f64),
    SetMix(Vec<AudioMixTrack>),
}

/// A non-blocking UI handle. libmpv is loaded and all its calls run on a
/// worker thread, keeping decoding and dynamic library loading out of egui.
pub struct PlaybackService {
    commands: Option<Sender<Command>>,
    snapshot: Arc<Mutex<PlaybackSnapshot>>,
    repaint_context: Option<egui::Context>,
}

impl Default for PlaybackService {
    fn default() -> Self {
        Self {
            commands: None,
            snapshot: Arc::new(Mutex::new(PlaybackSnapshot::default())),
            repaint_context: None,
        }
    }
}

impl PlaybackService {
    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn set_repaint_context(&mut self, context: egui::Context) {
        self.repaint_context = Some(context);
    }

    pub fn load(&mut self, file: PathBuf) {
        self.send(Command::Load(file));
    }

    pub fn toggle_pause(&mut self) {
        self.send(Command::TogglePause);
    }

    pub fn stop(&mut self) {
        self.send(Command::Stop);
    }

    pub fn seek(&mut self, seconds: f64) {
        if seconds.is_finite() {
            self.send(Command::Seek(seconds.max(0.0)));
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        if speed.is_finite() && (0.25..=4.0).contains(&speed) {
            self.send(Command::SetSpeed(speed));
        }
    }

    pub fn set_mix(&mut self, tracks: Vec<AudioMixTrack>) {
        self.send(Command::SetMix(tracks));
    }

    fn send(&mut self, command: Command) {
        let command = if let Some(sender) = &self.commands {
            match sender.send(command) {
                Ok(()) => return,
                Err(error) => error.0,
            }
        } else {
            command
        };

        self.start_worker();
        if let Some(sender) = &self.commands {
            let _ = sender.send(command);
        }
    }

    fn start_worker(&mut self) {
        let (sender, receiver) = mpsc::channel();
        self.commands = Some(sender);
        let snapshot = Arc::clone(&self.snapshot);
        let repaint_context = self.repaint_context.clone();
        thread::spawn(move || playback_worker(receiver, snapshot, repaint_context));
    }
}

fn publish(snapshot: &Arc<Mutex<PlaybackSnapshot>>, update: impl FnOnce(&mut PlaybackSnapshot)) {
    let mut snapshot = snapshot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    update(&mut snapshot);
}

fn playback_worker(
    commands: mpsc::Receiver<Command>,
    shared_snapshot: Arc<Mutex<PlaybackSnapshot>>,
    repaint_context: Option<egui::Context>,
) {
    let mut player = match MpvPlayer::new() {
        Ok(player) => player,
        Err(error) => {
            publish(&shared_snapshot, |snapshot| {
                snapshot.error = Some(error.to_string())
            });
            if let Some(context) = &repaint_context {
                context.request_repaint();
            }
            return;
        }
    };
    publish(&shared_snapshot, |snapshot| snapshot.error = None);
    if let Some(context) = &repaint_context {
        context.request_repaint();
    }

    let mut mix = vec![AudioMixTrack::new(1), AudioMixTrack::new(2)];
    let mut has_media = false;
    let mut last_status = std::time::Instant::now();
    loop {
        let mut updated = false;
        match commands.recv_timeout(Duration::from_millis(80)) {
            Ok(Command::Load(file)) => {
                publish(&shared_snapshot, |snapshot| {
                    snapshot.loading = true;
                    snapshot.error = None;
                });
                let result = player
                    .command(&["set", "pause", "yes"])
                    .and_then(|()| player.load(&file));
                if let Err(error) = result {
                    publish(&shared_snapshot, |snapshot| {
                        snapshot.loading = false;
                        snapshot.error = Some(error.to_string());
                    });
                } else {
                    has_media = true;
                    let deadline = std::time::Instant::now() + Duration::from_secs(2);
                    let mut track_ids = Vec::new();
                    while std::time::Instant::now() < deadline {
                        track_ids = player.audio_track_ids().unwrap_or_default();
                        if !track_ids.is_empty() {
                            break;
                        }
                        thread::sleep(Duration::from_millis(25));
                    }
                    let mut discovered_mix = track_ids
                        .iter()
                        .copied()
                        .map(AudioMixTrack::new)
                        .collect::<Vec<_>>();
                    for track in &mut discovered_mix {
                        if let Some(previous) = mix.iter().find(|previous| previous.id == track.id)
                        {
                            track.volume = previous.volume;
                            track.muted = previous.muted;
                        }
                    }
                    mix = discovered_mix;
                    let mix_result = if mix.is_empty() {
                        Ok(())
                    } else {
                        audio_mix_graph(&mix)
                            .map_err(|error| PlaybackError::Mpv(error.to_string()))
                            .and_then(|graph| player.command(&["set", "lavfi-complex", &graph]))
                    };
                    let resume_result = player.command(&["set", "pause", "no"]);
                    publish(&shared_snapshot, |snapshot| {
                        snapshot.loading = false;
                        snapshot.loaded_file = Some(file);
                        snapshot.audio_track_ids = track_ids;
                        snapshot.position_seconds = 0.0;
                        snapshot.duration_seconds = 0.0;
                        snapshot.error = mix_result
                            .err()
                            .or_else(|| resume_result.err())
                            .map(|error| error.to_string());
                    });
                }
                updated = true;
            }
            Ok(Command::TogglePause) => {
                if let Err(error) = player.command(&["cycle", "pause"]) {
                    publish(&shared_snapshot, |snapshot| {
                        snapshot.error = Some(error.to_string())
                    });
                }
                updated = true;
            }
            Ok(Command::Stop) => {
                if let Err(error) = player.command(&["stop"]) {
                    publish(&shared_snapshot, |snapshot| {
                        snapshot.error = Some(error.to_string())
                    });
                } else {
                    publish(&shared_snapshot, |snapshot| {
                        snapshot.loaded_file = None;
                        snapshot.loading = false;
                        snapshot.audio_track_ids.clear();
                        snapshot.position_seconds = 0.0;
                        snapshot.duration_seconds = 0.0;
                        has_media = false;
                    });
                }
                updated = true;
            }
            Ok(Command::Seek(seconds)) => {
                if let Err(error) =
                    player.command(&["seek", &format!("{seconds:.3}"), "absolute+exact"])
                {
                    publish(&shared_snapshot, |snapshot| {
                        snapshot.error = Some(error.to_string())
                    });
                }
                updated = true;
            }
            Ok(Command::SetSpeed(speed)) => {
                if let Err(error) = player.command(&["set", "speed", &format!("{speed:.3}")]) {
                    publish(&shared_snapshot, |snapshot| {
                        snapshot.error = Some(error.to_string())
                    });
                }
                updated = true;
            }
            Ok(Command::SetMix(tracks)) => {
                match audio_mix_graph(&tracks) {
                    Ok(graph) => match player.command(&["set", "lavfi-complex", &graph]) {
                        Ok(()) => {
                            mix = tracks;
                            publish(&shared_snapshot, |snapshot| snapshot.error = None);
                        }
                        Err(error) => publish(&shared_snapshot, |snapshot| {
                            snapshot.error = Some(format!("Could not update audio mix: {error}"))
                        }),
                    },
                    Err(error) => publish(&shared_snapshot, |snapshot| {
                        snapshot.error = Some(error.to_string())
                    }),
                }
                updated = true;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }

        if has_media && last_status.elapsed() >= Duration::from_millis(200) {
            let status = player.status();
            publish(&shared_snapshot, |snapshot| {
                snapshot.position_seconds = status.position.max(0.0);
                snapshot.duration_seconds = status.duration.max(0.0);
                snapshot.paused = status.paused;
                snapshot.speed = status.speed;
                if status.error.is_some() {
                    snapshot.error = status.error;
                }
            });
            last_status = std::time::Instant::now();
            updated = true;
        }
        if updated && let Some(context) = &repaint_context {
            context.request_repaint();
        }
    }
}

#[derive(Default)]
struct PlayerStatus {
    position: f64,
    duration: f64,
    paused: bool,
    speed: f64,
    error: Option<String>,
}

type ClientApiVersion = unsafe extern "C" fn() -> c_ulong;
type Create = unsafe extern "C" fn() -> *mut c_void;
type SetOptionString = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type Initialize = unsafe extern "C" fn(*mut c_void) -> c_int;
type MpvCommand = unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int;
type GetProperty = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type ErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type MpvFree = unsafe extern "C" fn(*mut c_void);
type TerminateDestroy = unsafe extern "C" fn(*mut c_void);

fn load_symbol<T: Copy>(
    library: &Library,
    name: &'static [u8],
    label: &'static str,
) -> Result<T, PlaybackError> {
    // SAFETY: the requested types below are declared by libmpv client.h.
    let symbol =
        unsafe { library.get::<T>(name) }.map_err(|_| PlaybackError::MissingSymbol(label))?;
    Ok(*symbol)
}

struct MpvPlayer {
    // Function pointers are valid only while this library remains open.
    _library: Library,
    handle: *mut c_void,
    set_option_string: SetOptionString,
    command: MpvCommand,
    get_property: GetProperty,
    error_string: ErrorString,
    mpv_free: MpvFree,
    terminate_destroy: TerminateDestroy,
}

impl MpvPlayer {
    fn new() -> Result<Self, PlaybackError> {
        Self::new_with_audio_output("auto")
    }

    fn new_with_audio_output(audio_output: &str) -> Result<Self, PlaybackError> {
        let library = load_mpv_library()?;
        let api_version: ClientApiVersion = load_symbol(
            &library,
            b"mpv_client_api_version\0",
            "mpv_client_api_version",
        )?;
        // SAFETY: the function returns an integer and has no preconditions.
        #[cfg(windows)]
        let raw_version = unsafe { api_version() } as u64;
        #[cfg(not(windows))]
        let raw_version = unsafe { api_version() };
        let major = ((raw_version >> 16) & 0xffff) as u32;
        let minor = (raw_version & 0xffff) as u32;
        if major != 2 {
            return Err(PlaybackError::UnsupportedApi { major, minor });
        }

        let create: Create = load_symbol(&library, b"mpv_create\0", "mpv_create")?;
        let set_option_string: SetOptionString = load_symbol(
            &library,
            b"mpv_set_option_string\0",
            "mpv_set_option_string",
        )?;
        let initialize: Initialize = load_symbol(&library, b"mpv_initialize\0", "mpv_initialize")?;
        let command: MpvCommand = load_symbol(&library, b"mpv_command\0", "mpv_command")?;
        let get_property: GetProperty =
            load_symbol(&library, b"mpv_get_property\0", "mpv_get_property")?;
        let error_string: ErrorString =
            load_symbol(&library, b"mpv_error_string\0", "mpv_error_string")?;
        let mpv_free: MpvFree = load_symbol(&library, b"mpv_free\0", "mpv_free")?;
        let terminate_destroy: TerminateDestroy = load_symbol(
            &library,
            b"mpv_terminate_destroy\0",
            "mpv_terminate_destroy",
        )?;

        // SAFETY: creates an opaque handle with no arguments.
        let handle = unsafe { create() };
        if handle.is_null() {
            return Err(PlaybackError::Mpv("mpv_create failed".to_owned()));
        }
        let mut player = Self {
            _library: library,
            handle,
            set_option_string,
            command,
            get_property,
            error_string,
            mpv_free,
            terminate_destroy,
        };
        player.set_option("vo", "null")?;
        player.set_option("ao", audio_output)?;
        player.set_option("force-window", "no")?;
        // SAFETY: valid, uninitialized handle; this transitions it to usable.
        let result = unsafe { initialize(player.handle) };
        player.check(result)?;
        Ok(player)
    }

    fn set_option(&mut self, name: &str, value: &str) -> Result<(), PlaybackError> {
        let name = CString::new(name)
            .map_err(|_| PlaybackError::Mpv("option name contains a NUL byte".to_owned()))?;
        let value = CString::new(value)
            .map_err(|_| PlaybackError::Mpv("option value contains a NUL byte".to_owned()))?;
        // SAFETY: valid handle and NUL-terminated strings.
        self.check(unsafe { (self.set_option_string)(self.handle, name.as_ptr(), value.as_ptr()) })
    }

    fn load(&mut self, path: &Path) -> Result<(), PlaybackError> {
        let path = path.to_string_lossy();
        self.command(&["loadfile", path.as_ref(), "replace"])
    }

    fn command(&mut self, args: &[&str]) -> Result<(), PlaybackError> {
        let args = args
            .iter()
            .map(|arg| {
                CString::new(*arg).map_err(|_| {
                    PlaybackError::Mpv("command argument contains a NUL byte".to_owned())
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut pointers = args.iter().map(|arg| arg.as_ptr()).collect::<Vec<_>>();
        pointers.push(std::ptr::null());
        // SAFETY: pointers form a NULL-terminated list of live C strings.
        let result = unsafe { (self.command)(self.handle, pointers.as_ptr()) };
        self.check(result)
    }

    fn get_i64_property(&mut self, name: &str) -> Result<i64, PlaybackError> {
        let name = CString::new(name)
            .map_err(|_| PlaybackError::Mpv("property name contains a NUL byte".to_owned()))?;
        let mut value = 0i64;
        // MPV_FORMAT_INT64 has ABI value 4.
        // SAFETY: libmpv writes one int64 for the requested format.
        let result = unsafe {
            (self.get_property)(
                self.handle,
                name.as_ptr(),
                4,
                (&mut value as *mut i64).cast(),
            )
        };
        self.check(result)?;
        Ok(value)
    }

    fn get_string_property(&mut self, name: &str) -> Result<String, PlaybackError> {
        let name = CString::new(name)
            .map_err(|_| PlaybackError::Mpv("property name contains a NUL byte".to_owned()))?;
        let mut value: *mut c_char = std::ptr::null_mut();
        // MPV_FORMAT_STRING has ABI value 1 and allocates a string for the client.
        // SAFETY: the output pointer is valid and freed with mpv_free below.
        let result = unsafe {
            (self.get_property)(
                self.handle,
                name.as_ptr(),
                1,
                (&mut value as *mut *mut c_char).cast(),
            )
        };
        self.check(result)?;
        if value.is_null() {
            return Ok(String::new());
        }
        // SAFETY: successful MPV_FORMAT_STRING returns an allocated NUL string.
        let text = unsafe { CStr::from_ptr(value) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: libmpv requires mpv_free for strings returned by get_property.
        unsafe { (self.mpv_free)(value.cast()) };
        Ok(text)
    }

    fn audio_track_ids(&mut self) -> Result<Vec<u32>, PlaybackError> {
        let count = self.get_i64_property("track-list/count")?.clamp(0, 256);
        let mut track_ids = Vec::new();
        for index in 0..count {
            let prefix = format!("track-list/{index}");
            if self.get_string_property(&format!("{prefix}/type"))? != "audio" {
                continue;
            }
            let id = self.get_i64_property(&format!("{prefix}/id"))?;
            if let Ok(id) = u32::try_from(id)
                && id > 0
            {
                track_ids.push(id);
            }
        }
        Ok(track_ids)
    }

    fn status(&mut self) -> PlayerStatus {
        let mut status = PlayerStatus::default();
        for (name, output) in [
            ("time-pos", &mut status.position),
            ("duration", &mut status.duration),
            ("speed", &mut status.speed),
        ] {
            let Ok(name) = CString::new(name) else {
                continue;
            };
            // MPV_FORMAT_DOUBLE has ABI value 5.
            // SAFETY: libmpv writes one double for the requested format.
            let result = unsafe {
                (self.get_property)(self.handle, name.as_ptr(), 5, (output as *mut f64).cast())
            };
            if result < 0 && name.to_bytes() == b"time-pos" {
                status.error = Some(self.error_message(result));
            }
        }
        let Ok(name) = CString::new("pause") else {
            return status;
        };
        let mut paused: c_int = 0;
        // MPV_FORMAT_FLAG has ABI value 3.
        // SAFETY: libmpv writes one int flag for the requested format.
        let result = unsafe {
            (self.get_property)(
                self.handle,
                name.as_ptr(),
                3,
                (&mut paused as *mut c_int).cast(),
            )
        };
        if result >= 0 {
            status.paused = paused != 0;
        }
        status
    }

    fn check(&self, result: c_int) -> Result<(), PlaybackError> {
        if result < 0 {
            Err(PlaybackError::Mpv(self.error_message(result)))
        } else {
            Ok(())
        }
    }

    fn error_message(&self, code: c_int) -> String {
        // SAFETY: mpv_error_string returns a static, NUL-terminated string.
        let message = unsafe { (self.error_string)(code) };
        if message.is_null() {
            format!("libmpv returned error {code}")
        } else {
            // SAFETY: the pointer returned by libmpv is non-null and static.
            unsafe { CStr::from_ptr(message) }
                .to_string_lossy()
                .into_owned()
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: called once while the function's library is still alive.
            unsafe { (self.terminate_destroy)(self.handle) };
            self.handle = std::ptr::null_mut();
        }
    }
}

fn library_names() -> &'static [&'static str] {
    if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so"]
    }
}

fn load_mpv_library() -> Result<Library, PlaybackError> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("SEGRA_LIBMPV_PATH") {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            candidates.push(path);
        } else {
            return Err(PlaybackError::LibraryNotFound(
                "SEGRA_LIBMPV_PATH must be an absolute path.".to_owned(),
            ));
        }
    }
    if let Some(directory) = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
    {
        candidates.extend(library_names().iter().map(|name| directory.join(name)));
    }
    candidates.extend(library_names().iter().map(PathBuf::from));

    let mut errors = Vec::new();
    for path in candidates {
        // SAFETY: only explicit absolute paths and standard library names are
        // loaded; media folders and the current working directory are excluded.
        match unsafe { Library::new(&path) } {
            Ok(library) => return Ok(library),
            Err(error) => errors.push(format!("{}: {error}", path.display())),
        }
    }
    Err(PlaybackError::LibraryNotFound(errors.join("; ")))
}

#[cfg(test)]
mod tests {
    use super::{AudioMixTrack, PlaybackError, audio_mix_graph};

    #[test]
    fn makes_a_synchronized_mix_graph_with_per_track_gain() {
        let mut voice = AudioMixTrack::new(2);
        voice.volume = 0.6;
        let graph = audio_mix_graph(&[AudioMixTrack::new(1), voice]).expect("valid graph");
        assert_eq!(
            graph,
            "[aid1]volume=1.000[segra1];[aid2]volume=0.600[segra2];[segra1][segra2]amix=inputs=2:duration=longest:normalize=0[ao]"
        );
    }

    #[test]
    fn mute_solo_gain_clamping_and_single_track_are_represented() {
        let mut muted = AudioMixTrack::new(7);
        muted.volume = 0.5;
        muted.muted = true;
        assert_eq!(audio_mix_graph(&[muted]).unwrap(), "[aid7]volume=0.000[ao]");

        let mut boosted = AudioMixTrack::new(4);
        boosted.volume = 10.0;
        assert_eq!(
            audio_mix_graph(&[boosted]).unwrap(),
            "[aid4]volume=2.000[ao]"
        );
    }

    #[test]
    fn rejects_empty_duplicate_and_non_finite_audio_graph_inputs() {
        assert!(matches!(
            audio_mix_graph(&[]),
            Err(PlaybackError::InvalidMix(_))
        ));
        assert!(matches!(
            audio_mix_graph(&[AudioMixTrack::new(1), AudioMixTrack::new(1)]),
            Err(PlaybackError::InvalidMix(_))
        ));
        let mut invalid = AudioMixTrack::new(2);
        invalid.volume = f32::NAN;
        assert!(matches!(
            audio_mix_graph(&[invalid]),
            Err(PlaybackError::InvalidMix(_))
        ));
    }

    #[test]
    fn libmpv_runtime_smoke_when_enabled() {
        if std::env::var_os("SEGRA_MPV_RUNTIME_SMOKE").is_none() {
            return;
        }

        let mut player = super::MpvPlayer::new_with_audio_output("null")
            .expect("CI installs the libmpv runtime for this smoke gate");
        let directory = tempfile::tempdir().expect("temporary media directory");
        let media_directory = directory.path().join("media with spaces");
        std::fs::create_dir(&media_directory).expect("media fixture directory");
        let wave_file = media_directory.join("silent preview.wav");
        write_test_wave(&wave_file);

        let graph = audio_mix_graph(&[AudioMixTrack::new(1)]).expect("single track graph");
        player
            .command(&["set", "lavfi-complex", &graph])
            .expect("mpv accepts the synchronized audio graph option");
        player
            .command(&["set", "pause", "yes"])
            .expect("mpv can hold while it inspects the track list");
        player
            .load(&wave_file)
            .expect("mpv loads a path containing spaces");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut duration = 0.0;
        let mut track_ids = Vec::new();
        while std::time::Instant::now() < deadline {
            duration = player.status().duration;
            track_ids = player.audio_track_ids().unwrap_or_default();
            if duration > 0.0 && !track_ids.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(duration > 0.0, "mpv should report the WAV duration");
        assert_eq!(track_ids, vec![1], "the WAV has one audio stream with ID 1");
        player
            .command(&["set", "pause", "no"])
            .expect("mpv resumes after track discovery");
        player
            .command(&["seek", "0.1", "absolute+exact"])
            .expect("mpv supports absolute exact seeks");
        player
            .command(&["set", "speed", "1.5"])
            .expect("mpv supports playback speed updates");
        player
            .command(&["cycle", "pause"])
            .expect("mpv supports pause toggles");
        player
            .command(&["cycle", "pause"])
            .expect("mpv supports resume toggles");
    }

    fn write_test_wave(path: &std::path::Path) {
        let sample_rate = 8_000u32;
        let data_size = sample_rate / 4 * 2;
        let mut bytes = Vec::with_capacity(44 + data_size as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_size).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_size.to_le_bytes());
        bytes.resize(44 + data_size as usize, 0);
        std::fs::write(path, bytes).expect("write WAV fixture");
    }
}
