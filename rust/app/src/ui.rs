use crate::{
    AudioMixTrack, MediaItem, MediaKind, MediaLibrary, ObsRuntimeService, ObsRuntimeStatus,
    PlaybackService, PowerEvent, SettingsDocument, audio_mix_graph,
};
use eframe::egui::{self, Align, Color32, FontId, Layout, RichText, Stroke, Vec2};
use std::sync::mpsc::{self, Receiver};

const SIDEBAR: Color32 = Color32::from_rgb(19, 39, 51);
const BACKGROUND: Color32 = Color32::from_rgb(16, 28, 38);
const CARD: Color32 = Color32::from_rgb(21, 35, 47);
const CARD_HOVER: Color32 = Color32::from_rgb(29, 46, 60);
const BORDER: Color32 = Color32::from_rgb(52, 67, 80);
const ACCENT: Color32 = Color32::from_rgb(254, 203, 0);
const MUTED: Color32 = Color32::from_rgb(153, 168, 181);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Replay,
    Clips,
    Highlights,
    Sessions,
    Editor,
    Settings,
}

impl Page {
    pub const ALL: [Self; 6] = [
        Self::Replay,
        Self::Clips,
        Self::Highlights,
        Self::Sessions,
        Self::Editor,
        Self::Settings,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Replay => "Replay buffer",
            Self::Clips => "Clips",
            Self::Highlights => "Highlights",
            Self::Sessions => "Sessions",
            Self::Editor => "Video editor",
            Self::Settings => "Settings",
        }
    }

    const fn icon(self) -> &'static str {
        match self {
            Self::Replay => "R",
            Self::Clips => "C",
            Self::Highlights => "H",
            Self::Sessions => "S",
            Self::Editor => "E",
            Self::Settings => "S",
        }
    }

    const fn description(self) -> &'static str {
        match self {
            Self::Replay => "Capture status and your recent replay buffer.",
            Self::Clips => "Review and organize your saved clips.",
            Self::Highlights => "Browse the moments Segra found for you.",
            Self::Sessions => "Find recordings grouped into game sessions.",
            Self::Editor => "Trim, arrange, and mix your recording tracks.",
            Self::Settings => "Manage capture, storage, hotkeys, and app preferences.",
        }
    }
}

impl PowerEvent {
    const fn status_text(self) -> &'static str {
        match self {
            Self::Suspend => "System suspend detected",
            Self::Resume => "System resumed from sleep",
        }
    }
}

pub struct UiState {
    pub page: Page,
    pub settings: SettingsDocument,
    pub media_library: MediaLibrary,
    library_loading: bool,
    pub settings_error: Option<String>,
    pub power_monitor_error: Option<String>,
    pub last_power_event: Option<PowerEvent>,
    pub obs_runtime: ObsRuntimeService,
    last_saved_session_path: Option<std::path::PathBuf>,
    last_saved_replay_path: Option<std::path::PathBuf>,
    replay_buffer_duration_draft: i64,
    replay_buffer_max_size_draft: i64,
    playback: PlaybackService,
    editor: EditorState,
}

struct EditorState {
    selected_file: Option<std::path::PathBuf>,
    seek_position: f64,
    speed: f64,
    audio_tracks: Vec<AudioMixTrack>,
    track_file: Option<std::path::PathBuf>,
    seeking: bool,
    mix_error: Option<String>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            selected_file: None,
            seek_position: 0.0,
            speed: 1.0,
            audio_tracks: vec![AudioMixTrack::new(1), AudioMixTrack::new(2)],
            track_file: None,
            seeking: false,
            mix_error: None,
        }
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self::empty(SettingsDocument::load())
    }
}

impl UiState {
    pub fn new(settings: SettingsDocument) -> Self {
        let media_library = MediaLibrary::load(&settings);
        Self::with_library(settings, media_library, false)
    }

    fn empty(settings: SettingsDocument) -> Self {
        Self::with_library(settings, MediaLibrary::default(), false)
    }

    fn loading(settings: SettingsDocument) -> Self {
        Self::with_library(settings, MediaLibrary::default(), true)
    }

    fn with_library(
        settings: SettingsDocument,
        media_library: MediaLibrary,
        library_loading: bool,
    ) -> Self {
        let replay_buffer_duration_draft =
            settings.int_value("replayBufferDuration", 30).clamp(5, 600);
        let replay_buffer_max_size_draft = settings
            .int_value("replayBufferMaxSize", 1000)
            .clamp(100, 5000);
        Self {
            page: Page::Replay,
            settings,
            media_library,
            library_loading,
            settings_error: None,
            power_monitor_error: None,
            last_power_event: None,
            obs_runtime: ObsRuntimeService::default(),
            last_saved_session_path: None,
            last_saved_replay_path: None,
            replay_buffer_duration_draft,
            replay_buffer_max_size_draft,
            playback: PlaybackService::default(),
            editor: EditorState::default(),
        }
    }

    fn finish_library_load(&mut self, media_library: MediaLibrary) {
        self.media_library = media_library;
        self.library_loading = false;
    }

    fn sync_playback(&mut self) {
        let snapshot = self.playback.snapshot();
        if !self.editor.seeking {
            self.editor.seek_position = snapshot.position_seconds;
        }
        if let Some(file) = &snapshot.loaded_file {
            if self.editor.track_file.as_ref() != Some(file) {
                self.editor.track_file = Some(file.clone());
                self.editor.audio_tracks = snapshot
                    .audio_track_ids
                    .iter()
                    .copied()
                    .map(AudioMixTrack::new)
                    .collect();
            }
        } else {
            self.editor.track_file = None;
        }
    }

    fn set_repaint_context(&mut self, context: egui::Context) {
        self.playback.set_repaint_context(context);
    }
}

pub struct SegraApp {
    state: UiState,
    media_loader: Receiver<MediaLibrary>,
    #[cfg(windows)]
    power_monitor: Option<crate::platform::power::PowerMonitor>,
}

impl SegraApp {
    pub fn new(context: egui::Context) -> Self {
        configure_theme(&context);
        let settings = SettingsDocument::load();
        let scan_settings = settings.clone();
        let mut state = UiState::loading(settings);
        state.obs_runtime.initialize_capture();
        state.set_repaint_context(context.clone());
        let (sender, media_loader) = mpsc::channel();
        let repaint_context = context.clone();
        std::thread::spawn(move || {
            let _ = sender.send(MediaLibrary::load(&scan_settings));
            repaint_context.request_repaint();
        });

        #[cfg(windows)]
        let (state, power_monitor) = {
            let mut state = state;
            let power_monitor = match crate::platform::power::PowerMonitor::start() {
                Ok(monitor) => Some(monitor),
                Err(error) => {
                    state.power_monitor_error =
                        Some(format!("Could not monitor system power: {error}"));
                    None
                }
            };
            (state, power_monitor)
        };
        #[cfg(not(windows))]
        let state = state;
        Self {
            state,
            media_loader,
            #[cfg(windows)]
            power_monitor,
        }
    }
}

impl eframe::App for SegraApp {
    fn logic(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        if let Ok(media_library) = self.media_loader.try_recv() {
            self.state.finish_library_load(media_library);
            context.request_repaint();
        }
        if let ObsRuntimeStatus::SessionSaved { path, .. } = self.state.obs_runtime.status()
            && self.state.last_saved_session_path.as_ref() != Some(&path)
        {
            self.state.media_library = MediaLibrary::load(&self.state.settings);
            self.state.last_saved_session_path = Some(path);
            context.request_repaint();
        }
        if let ObsRuntimeStatus::ReplayBufferSaved { path, .. } = self.state.obs_runtime.status()
            && self.state.last_saved_replay_path.as_ref() != Some(&path)
        {
            self.state.media_library = MediaLibrary::load(&self.state.settings);
            self.state.last_saved_replay_path = Some(path);
            context.request_repaint();
        }
        self.state.sync_playback();
        if matches!(
            self.state.obs_runtime.status(),
            ObsRuntimeStatus::Starting
                | ObsRuntimeStatus::StartingRecording { .. }
                | ObsRuntimeStatus::StoppingRecording { .. }
                | ObsRuntimeStatus::StartingReplayBuffer { .. }
                | ObsRuntimeStatus::SavingReplayBuffer { .. }
                | ObsRuntimeStatus::StoppingReplayBuffer { .. }
        ) {
            context.request_repaint_after(std::time::Duration::from_millis(150));
        }
        #[cfg(windows)]
        if let Some(monitor) = &self.power_monitor {
            while let Ok(event) = monitor.try_recv() {
                self.state.last_power_event = Some(event);
                context.request_repaint();
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        render_ui(ui, &mut self.state);
    }
}

pub fn render_ui(ui: &mut egui::Ui, state: &mut UiState) {
    configure_theme(ui.ctx());
    egui::Panel::top("segra_top_bar")
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(SIDEBAR)
                .inner_margin(egui::Margin::symmetric(24, 14)),
        )
        .show(ui, draw_top_bar);
    egui::Panel::left("segra_navigation")
        .resizable(false)
        .default_size(224.0)
        .frame(
            egui::Frame::new()
                .fill(SIDEBAR)
                .inner_margin(egui::Margin::same(16)),
        )
        .show(ui, |ui| draw_navigation(ui, state));
    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(BACKGROUND)
                .inner_margin(egui::Margin::same(32)),
        )
        .show(ui, |ui| draw_page(ui, state));
}

fn draw_top_bar(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("SEGRA")
                .size(18.0)
                .strong()
                .color(Color32::WHITE),
        );
        ui.label(
            RichText::new("CAPTURE COMPANION")
                .size(10.0)
                .strong()
                .color(MUTED),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new("Capture engine not connected")
                    .size(12.0)
                    .color(MUTED),
            );
        });
    });
}

fn draw_navigation(ui: &mut egui::Ui, state: &mut UiState) {
    ui.add_space(4.0);
    ui.label(
        RichText::new("YOUR LIBRARY")
            .size(10.0)
            .strong()
            .color(MUTED),
    );
    ui.add_space(10.0);

    for page in [Page::Replay, Page::Clips, Page::Highlights, Page::Sessions] {
        nav_button(ui, state, page);
    }

    ui.add_space(24.0);
    ui.label(RichText::new("CREATE").size(10.0).strong().color(MUTED));
    ui.add_space(10.0);
    nav_button(ui, state, Page::Editor);

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.add_space(8.0);
        nav_button(ui, state, Page::Settings);
        ui.add_space(22.0);
        ui.label(RichText::new("NATIVE RUST BUILD").size(10.0).color(MUTED));
    });
}

fn nav_button(ui: &mut egui::Ui, state: &mut UiState, page: Page) {
    let selected = state.page == page;
    let text = RichText::new(page.label()).size(13.0).color(if selected {
        ACCENT
    } else {
        Color32::from_rgb(218, 226, 233)
    });
    let button =
        egui::Button::selectable(selected, text).min_size(Vec2::new(ui.available_width(), 38.0));
    if ui.add(button).clicked() {
        state.page = page;
    }
}

fn draw_page(ui: &mut egui::Ui, state: &mut UiState) {
    ui.set_max_width(1180.0);
    ui.heading(
        RichText::new(state.page.label())
            .size(28.0)
            .strong()
            .color(Color32::WHITE),
    );
    ui.add_space(4.0);
    ui.label(
        RichText::new(state.page.description())
            .size(13.0)
            .color(MUTED),
    );
    ui.add_space(24.0);

    match state.page {
        Page::Replay => draw_replay_page(ui, state),
        Page::Clips | Page::Highlights | Page::Sessions => {
            draw_library_page(ui, state.page, &state.media_library, state.library_loading)
        }
        Page::Editor => draw_editor_page(ui, state),
        Page::Settings => draw_settings_page(ui, state),
    }
}

fn draw_replay_page(ui: &mut egui::Ui, state: &mut UiState) {
    let recent_buffers = state
        .media_library
        .items(MediaKind::Buffer)
        .take(4)
        .cloned()
        .collect::<Vec<_>>();
    let obs_status = state.obs_runtime.status();
    if let Some(error) = &state.power_monitor_error {
        warning_card(ui, error);
        ui.add_space(14.0);
    }
    if let Some(event) = state.last_power_event {
        ui.label(RichText::new(event.status_text()).size(12.0).color(MUTED));
        ui.add_space(8.0);
    }
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new("Replay buffer")
                        .size(17.0)
                        .strong()
                        .color(Color32::WHITE),
                );
                ui.add_space(4.0);
                ui.label(RichText::new(obs_status.message()).color(MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let pill = if matches!(
                    &obs_status,
                    ObsRuntimeStatus::CanvasReady { .. }
                        | ObsRuntimeStatus::SessionSaved { .. }
                        | ObsRuntimeStatus::ReplayBufferStopped { .. }
                ) {
                    "Desktop capture ready"
                } else if matches!(&obs_status, ObsRuntimeStatus::ReplayBuffering { .. }) {
                    "Buffering"
                } else if matches!(&obs_status, ObsRuntimeStatus::ReplayBufferSaved { .. }) {
                    "Replay saved"
                } else if matches!(
                    &obs_status,
                    ObsRuntimeStatus::SavingReplayBuffer { .. }
                        | ObsRuntimeStatus::StoppingReplayBuffer { .. }
                ) {
                    "Saving replay"
                } else if matches!(
                    &obs_status,
                    ObsRuntimeStatus::Recording { .. }
                        | ObsRuntimeStatus::RecordingStopFailed { .. }
                ) {
                    "Recording"
                } else if obs_status.is_initialized() {
                    "OBS runtime loaded"
                } else if matches!(
                    &obs_status,
                    ObsRuntimeStatus::Starting
                        | ObsRuntimeStatus::StartingRecording { .. }
                        | ObsRuntimeStatus::StartingReplayBuffer { .. }
                ) {
                    "Starting OBS"
                } else if matches!(&obs_status, ObsRuntimeStatus::StoppingRecording { .. }) {
                    "Saving session"
                } else {
                    "OBS unavailable"
                };
                status_pill(ui, pill)
            });
        });
        ui.add_space(20.0);
        ui.separator();
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("REC").size(26.0).strong().color(ACCENT));
            ui.add_space(6.0);
            ui.label(
                RichText::new(match &obs_status {
                    ObsRuntimeStatus::Recording { .. }
                    | ObsRuntimeStatus::RecordingStopFailed { .. } => "Session recording",
                    ObsRuntimeStatus::SessionSaved { .. } => "Session saved",
                    ObsRuntimeStatus::ReplayBuffering { .. } => "Replay buffer is recording",
                    ObsRuntimeStatus::SavingReplayBuffer { .. } => "Saving the replay buffer",
                    ObsRuntimeStatus::ReplayBufferSaved { .. } => "Replay buffer saved",
                    ObsRuntimeStatus::CanvasReady { .. } => "Desktop capture is ready",
                    ObsRuntimeStatus::StartingRecording { .. } => "Starting desktop capture",
                    ObsRuntimeStatus::StoppingRecording { .. } => "Finalizing the session file",
                    ObsRuntimeStatus::StartingReplayBuffer { .. } => "Starting the replay buffer",
                    ObsRuntimeStatus::StoppingReplayBuffer { .. } => "Stopping the replay buffer",
                    _ if obs_status.is_initialized() => "OBS runtime is ready",
                    _ => "OBS capture runtime",
                })
                    .size(15.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Windows capture uses the primary display, your saved resolution and frame rate, default desktop audio when OBS exposes it, and MP4 output. Buffer mode can save recent footage. Game/window sources, selected devices, and hardware encoders are still in progress.",
                )
                .color(MUTED),
            );
        });
        ui.add_space(18.0);
        if matches!(
            &obs_status,
            ObsRuntimeStatus::Failed(_) | ObsRuntimeStatus::NotStarted
        ) && ui.button("Retry OBS startup").clicked()
        {
            state.obs_runtime.initialize_capture();
        }
        #[cfg(windows)]
        match &obs_status {
            ObsRuntimeStatus::CanvasReady { .. }
            | ObsRuntimeStatus::SessionSaved { .. }
            | ObsRuntimeStatus::ReplayBufferStopped { .. } => {
                let mode = state
                    .settings
                    .string_value("recordingMode")
                    .unwrap_or("Hybrid");
                if mode == "Buffer" {
                    if ui.button("Start replay buffer").clicked() {
                        state.obs_runtime.start_replay_buffer(&state.settings);
                    }
                } else {
                    if ui.button("Start session recording").clicked() {
                        state.obs_runtime.start_manual_session(&state.settings);
                    }
                    if mode == "Hybrid" {
                        ui.label(RichText::new("Hybrid mode currently starts the session recording only; its replay buffer is still in progress.").color(MUTED));
                    }
                }
            }
            ObsRuntimeStatus::ReplayBuffering { .. }
            | ObsRuntimeStatus::ReplayBufferSaved { .. }
            | ObsRuntimeStatus::ReplayBufferSaveFailed { .. } => {
                if ui.button("Save replay buffer").clicked() {
                    state.obs_runtime.save_replay_buffer();
                }
                if ui.button("Stop replay buffer").clicked() {
                    state.obs_runtime.stop_replay_buffer();
                }
            }
            ObsRuntimeStatus::ReplayBufferStopFailed { .. }
                if ui.button("Retry stopping replay buffer").clicked() =>
            {
                state.obs_runtime.stop_replay_buffer();
            }
            ObsRuntimeStatus::ReplayBufferStopFailed { .. } => {}
            _ => {}
        }
        if matches!(
            &obs_status,
            ObsRuntimeStatus::Recording { .. } | ObsRuntimeStatus::RecordingStopFailed { .. }
        ) && ui.button("Stop session recording").clicked()
        {
            state.obs_runtime.stop_manual_session();
        }
        #[cfg(not(windows))]
        if obs_status.is_initialized() {
            ui.label(RichText::new("Manual desktop recording is currently implemented on Windows; Linux capture remains open.").color(MUTED));
        }
    });
    ui.add_space(18.0);
    ui.columns(2, |columns| {
        card(&mut columns[0], |ui| {
            section_title(ui, "Recent activity");
            ui.add_space(10.0);
            if recent_buffers.is_empty() {
                let message = if state.library_loading {
                    "Loading saved replay buffers…"
                } else {
                    "No saved replay buffers were found in the library."
                };
                ui.label(RichText::new(message).color(MUTED));
            } else {
                for item in &recent_buffers {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&item.title).strong().color(Color32::WHITE));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            status_pill(ui, &item.duration)
                        });
                    });
                    ui.label(RichText::new(&item.game).size(11.0).color(MUTED));
                    ui.add_space(6.0);
                }
            }
        });
        card(&mut columns[1], |ui| {
            section_title(ui, "Capture setup");
            ui.add_space(10.0);
            ui.label(RichText::new("The native integration targets Segra's pinned OBS 32.2.2 runtime. Windows now supports manual sessions and a saved replay buffer. Automatic always-on capture, Hybrid mode, hotkey integration, and non-Windows capture remain open.").color(MUTED));
        });
    });
}

fn draw_library_page(ui: &mut egui::Ui, page: Page, library: &MediaLibrary, library_loading: bool) {
    let kind = match page {
        Page::Clips => MediaKind::Clip,
        Page::Highlights => MediaKind::Highlight,
        Page::Sessions => MediaKind::Session,
        _ => return,
    };
    let items = library.items(kind).collect::<Vec<_>>();
    if items.is_empty() {
        card(ui, |ui| {
            ui.set_min_height(230.0);
            ui.vertical_centered(|ui| {
                ui.add_space(48.0);
                ui.label(RichText::new(page.icon()).size(34.0).color(ACCENT));
                ui.add_space(12.0);
                let heading = if library_loading {
                    format!("Loading {} library…", page.label())
                } else {
                    format!("No {}s found", kind.label())
                };
                ui.label(RichText::new(heading).size(16.0).strong().color(Color32::WHITE));
                ui.add_space(6.0);
                if !library_loading {
                    ui.label(
                        RichText::new(
                            "Segra metadata entries appear here when their video files are present.",
                        )
                        .color(MUTED),
                    );
                }
            });
        });
    } else {
        ui.horizontal(|ui| {
            section_title(
                ui,
                &format!(
                    "{} {}{}",
                    items.len(),
                    kind.label(),
                    if items.len() == 1 { "" } else { "s" }
                ),
            );
            if library.skipped_entries() > 0 {
                ui.label(
                    RichText::new(format!("{} entries skipped", library.skipped_entries()))
                        .size(11.0)
                        .color(MUTED),
                );
            }
        });
        ui.add_space(12.0);
        for item in items {
            draw_media_item(ui, item);
            ui.add_space(8.0);
        }
    }
}

fn draw_media_item(ui: &mut egui::Ui, item: &MediaItem) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(if item.title.is_empty() {
                        &item.file_name
                    } else {
                        &item.title
                    })
                    .size(15.0)
                    .strong()
                    .color(Color32::WHITE),
                );
                ui.add_space(3.0);
                ui.label(
                    RichText::new(format!("{} · {}", item.game, item.file_name))
                        .size(11.0)
                        .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_pill(
                    ui,
                    if item.duration.is_empty() {
                        "Duration unknown"
                    } else {
                        &item.duration
                    },
                );
            });
        });
        ui.add_space(4.0);
        ui.label(
            RichText::new(item.file_path.display().to_string())
                .size(10.0)
                .color(MUTED),
        );
    });
}

fn draw_editor_page(ui: &mut egui::Ui, state: &mut UiState) {
    let items = [
        MediaKind::Clip,
        MediaKind::Highlight,
        MediaKind::Session,
        MediaKind::Buffer,
    ]
    .into_iter()
    .flat_map(|kind| state.media_library.items(kind).cloned())
    .collect::<Vec<_>>();
    let snapshot = state.playback.snapshot();
    let selected_label = state
        .editor
        .selected_file
        .as_ref()
        .and_then(|path| items.iter().find(|item| &item.file_path == path))
        .map(|item| item.title.as_str())
        .unwrap_or("Choose a saved recording");

    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Playback")
                    .size(15.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_pill(
                    ui,
                    if snapshot.loading {
                        "Loading media"
                    } else if snapshot.loaded_file.is_some() {
                        if snapshot.paused { "Paused" } else { "Playing" }
                    } else {
                        "No media loaded"
                    },
                )
            });
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            egui::ComboBox::from_label("Saved media")
                .selected_text(selected_label)
                .width(ui.available_width().min(440.0))
                .show_ui(ui, |ui| {
                    for item in &items {
                        let title = if item.title.is_empty() {
                            item.file_name.clone()
                        } else {
                            item.title.clone()
                        };
                        ui.selectable_value(
                            &mut state.editor.selected_file,
                            Some(item.file_path.clone()),
                            format!("{} · {}", title, item.game),
                        );
                    }
                });

            let same_file = snapshot.loaded_file.as_ref() == state.editor.selected_file.as_ref();
            let action = if same_file {
                if snapshot.paused { "Play" } else { "Pause" }
            } else {
                "Load and play"
            };
            if ui
                .add_enabled(
                    state.editor.selected_file.is_some(),
                    egui::Button::new(action),
                )
                .clicked()
            {
                if same_file {
                    state.playback.toggle_pause();
                } else if let Some(path) = &state.editor.selected_file {
                    state.playback.set_mix(state.editor.audio_tracks.clone());
                    state.playback.load(path.clone());
                }
            }
            if ui
                .add_enabled(snapshot.loaded_file.is_some(), egui::Button::new("Stop"))
                .clicked()
            {
                state.playback.stop();
            }
        });
        if items.is_empty() {
            ui.label(
                RichText::new("Add a recording to Segra's library before opening it here.")
                    .size(11.0)
                    .color(MUTED),
            );
        } else if selected_label == "Choose a saved recording" {
            ui.label(
                RichText::new("Choose a clip, highlight, replay buffer, or full session.")
                    .size(11.0)
                    .color(MUTED),
            );
        }
        ui.add_space(16.0);
        let preview = ui.available_size_before_wrap().x.min(760.0);
        let preview_rect = ui.allocate_space(Vec2::new(preview, preview * 0.42)).1;
        ui.painter()
            .rect_filled(preview_rect, 8.0, Color32::from_rgb(10, 20, 28));
        ui.painter().text(
            preview_rect.center(),
            egui::Align2::CENTER_CENTER,
            "libmpv audio preview · video render interop pending",
            FontId::proportional(15.0),
            MUTED,
        );
        ui.add_space(18.0);
        section_title(
            ui,
            state
                .editor
                .selected_file
                .as_ref()
                .and_then(|path| path.file_name())
                .and_then(|name| name.to_str())
                .unwrap_or("Timeline"),
        );
        ui.add_space(10.0);
        draw_timeline(ui, &state.editor.audio_tracks, &snapshot);
        ui.add_space(8.0);
        let duration = snapshot.duration_seconds.max(1.0);
        state.editor.seek_position = state.editor.seek_position.clamp(0.0, duration);
        let seek = ui.add_enabled(
            snapshot.loaded_file.is_some(),
            egui::Slider::new(&mut state.editor.seek_position, 0.0..=duration)
                .show_value(false)
                .text("Position"),
        );
        if seek.dragged() {
            state.editor.seeking = true;
        } else if seek.changed() || state.editor.seeking {
            state.editor.seeking = false;
            state.playback.seek(state.editor.seek_position);
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format_time(snapshot.position_seconds))
                    .size(11.0)
                    .color(MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format_time(snapshot.duration_seconds))
                        .size(11.0)
                        .color(MUTED),
                );
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Playback speed").size(11.0).color(MUTED));
            let speed = ui.add_enabled(
                snapshot.loaded_file.is_some(),
                egui::Slider::new(&mut state.editor.speed, 0.25..=4.0)
                    .step_by(0.05)
                    .text("Playback speed")
                    .suffix("×"),
            );
            if speed.changed() && snapshot.loaded_file.is_some() {
                state.playback.set_speed(state.editor.speed);
            }
        });

        ui.add_space(14.0);
        section_title(ui, "Synchronized audio tracks");
        ui.label(
            RichText::new("Match these IDs to the recording's audio streams. Gain is linear and each lane can be muted.")
                .size(11.0)
                .color(MUTED),
        );
        let mut mix_changed = false;
        for (index, track) in state.editor.audio_tracks.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                mix_changed |= ui
                    .add(
                        egui::DragValue::new(&mut track.id)
                            .range(1..=64)
                            .prefix(format!("Audio track {} ID: ", index + 1)),
                    )
                    .changed();
                mix_changed |= ui.checkbox(&mut track.muted, "Muted").changed();
                mix_changed |= ui
                    .add(
                        egui::Slider::new(&mut track.volume, 0.0..=2.0)
                            .step_by(0.05)
                            .text(format!("Audio track {} gain", index + 1)),
                    )
                    .changed();
            });
        }
        if mix_changed {
            if let Err(error) = audio_mix_graph(&state.editor.audio_tracks) {
                state.editor.mix_error = Some(error.to_string());
            } else {
                state.editor.mix_error = None;
            }
        }
        if state.editor.audio_tracks.is_empty() && snapshot.loaded_file.is_some() {
            ui.label(
                RichText::new("This recording has no audio streams to mix.")
                    .size(11.0)
                    .color(MUTED),
            );
        }
        if ui
            .add_enabled(
                snapshot.loaded_file.is_some() && !state.editor.audio_tracks.is_empty(),
                egui::Button::new("Apply audio mix"),
            )
            .clicked()
        {
            state.playback.set_mix(state.editor.audio_tracks.clone());
        }
        if let Some(error) = &state.editor.mix_error {
            ui.add_space(6.0);
            warning_card(ui, error);
        }
        ui.label(
            RichText::new("libmpv supplies native audio decoding; video is muted in this prototype until its renderer is attached to the egui surface.")
                .size(11.0)
                .color(MUTED),
        );
        if let Some(error) = &snapshot.error {
            ui.add_space(8.0);
            warning_card(ui, error);
        }
    });
}

fn draw_timeline(ui: &mut egui::Ui, tracks: &[AudioMixTrack], playback: &crate::PlaybackSnapshot) {
    let height = 48.0 + tracks.len() as f32 * 29.0;
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let painter = ui.painter();
    let ruler = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), 26.0));
    painter.rect_filled(ruler, 5.0, Color32::from_rgb(18, 31, 42));
    for tick in 0..=10 {
        let x = egui::lerp(rect.left()..=rect.right(), tick as f32 / 10.0);
        painter.line_segment(
            [
                egui::pos2(x, ruler.top() + 15.0),
                egui::pos2(x, ruler.bottom()),
            ],
            Stroke::new(1.0, BORDER),
        );
        painter.text(
            egui::pos2(x + 3.0, ruler.top() + 2.0),
            egui::Align2::LEFT_TOP,
            format_time(playback.duration_seconds * tick as f64 / 10.0),
            FontId::proportional(9.0),
            MUTED,
        );
    }
    for (row, label) in std::iter::once("Video".to_owned())
        .chain(tracks.iter().map(|track| format!("Audio {}", track.id)))
        .enumerate()
    {
        let y = ruler.bottom() + 8.0 + row as f32 * 29.0;
        painter.text(
            egui::pos2(rect.left(), y + 7.0),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(10.0),
            MUTED,
        );
        let lane = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 64.0, y),
            Vec2::new((rect.width() - 64.0).max(1.0), 22.0),
        );
        painter.rect_filled(lane, 4.0, Color32::from_rgb(28, 45, 58));
        painter.rect_filled(
            egui::Rect::from_min_size(lane.min, Vec2::new(lane.width(), lane.height())),
            4.0,
            if row == 0 {
                Color32::from_rgb(43, 89, 112)
            } else {
                Color32::from_rgb(39, 73, 91)
            },
        );
    }
    if playback.duration_seconds > 0.0 {
        let progress = (playback.position_seconds / playback.duration_seconds).clamp(0.0, 1.0);
        let x = egui::lerp(rect.left()..=rect.right(), progress as f32);
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            Stroke::new(2.0, ACCENT),
        );
    }
}

fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "0:00".to_owned();
    }
    let whole = seconds.floor() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

fn draw_settings_page(ui: &mut egui::Ui, state: &mut UiState) {
    if let Some(warning) = state.settings.load_warning() {
        warning_card(ui, warning);
        ui.add_space(14.0);
    }
    if let Some(error) = &state.settings_error {
        warning_card(ui, error);
        ui.add_space(14.0);
    }

    ui.columns(2, |columns| {
        card(&mut columns[0], |ui| {
            section_title(ui, "General");
            ui.add_space(8.0);
            settings_toggle(ui, &mut state.settings, &mut state.settings_error, "Receive beta updates", "receiveBetaUpdates", false);
            settings_toggle(ui, &mut state.settings, &mut state.settings_error, "Airplane mode", "airplaneMode", false);
            settings_toggle(ui, &mut state.settings, &mut state.settings_error, "Show release notes", "showReleaseNotes", true);
        });
        card(&mut columns[1], |ui| {
            section_title(ui, "Capture and storage");
            ui.add_space(8.0);
            let current_mode = state
                .settings
                .string_value("recordingMode")
                .unwrap_or("Hybrid")
                .to_owned();
            let mut recording_mode = current_mode.clone();
            let mode_label = match current_mode.as_str() {
                "Session" => "Session recording",
                "Buffer" => "Replay buffer",
                "Hybrid" => "Hybrid (session + buffer)",
                _ => "Choose a recording mode",
            };
            ui.add_enabled_ui(state.settings.is_writable(), |ui| {
                egui::ComboBox::from_label("Recording mode")
                    .selected_text(mode_label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut recording_mode,
                            "Hybrid".to_owned(),
                            "Hybrid (session + buffer)",
                        );
                        ui.selectable_value(
                            &mut recording_mode,
                            "Session".to_owned(),
                            "Session recording",
                        );
                        ui.selectable_value(
                            &mut recording_mode,
                            "Buffer".to_owned(),
                            "Replay buffer",
                        );
                    });
            });
            if recording_mode != current_mode {
                if let Err(save_error) = state.settings.set_string("recordingMode", recording_mode)
                {
                    state.settings_error = Some(format!("Could not save settings: {save_error}"));
                } else {
                    state.settings_error = None;
                }
            }

            ui.add_space(8.0);
            let mode_description = match state.settings.string_value("recordingMode") {
                Some("Session") => "Save each game session as a recording.",
                Some("Buffer") => "Keep a rolling replay buffer and save clips on demand.",
                _ => "Record game sessions and keep replay clips available.",
            };
            ui.label(RichText::new(mode_description).color(MUTED));
            ui.add_space(8.0);
            settings_toggle(
                ui,
                &mut state.settings,
                &mut state.settings_error,
                "Always-on replay buffer",
                "alwaysOnReplayBuffer",
                false,
            );
            settings_int_slider(
                ui,
                &mut state.settings,
                &mut state.settings_error,
                &mut state.replay_buffer_duration_draft,
                "Replay buffer duration (seconds)",
                "replayBufferDuration",
                5..=600,
            );
            settings_int_slider(
                ui,
                &mut state.settings,
                &mut state.settings_error,
                &mut state.replay_buffer_max_size_draft,
                "Replay buffer max size (MB)",
                "replayBufferMaxSize",
                100..=5000,
            );
            settings_toggle(
                ui,
                &mut state.settings,
                &mut state.settings_error,
                "Clear buffer after saving",
                "clearReplayBufferAfterSave",
                true,
            );
            ui.add_space(8.0);
            ui.label(RichText::new("Input devices, video quality, and game-specific overrides are not editable in this panel yet.").color(MUTED));
            ui.add_space(14.0);
            ui.label(RichText::new("Settings file").size(11.0).strong().color(Color32::WHITE));
            ui.label(RichText::new(state.settings.path().display().to_string()).size(11.0).color(MUTED));
        });
    });
}

fn settings_int_slider(
    ui: &mut egui::Ui,
    settings: &mut SettingsDocument,
    error: &mut Option<String>,
    draft: &mut i64,
    label: &str,
    key: &str,
    range: std::ops::RangeInclusive<i64>,
) {
    let response = ui.add_enabled(
        settings.is_writable(),
        egui::Slider::new(draft, range).text(label),
    );
    let pointer_down = ui.ctx().input(|input| input.pointer.any_down());
    if response.drag_stopped() || (response.changed() && !pointer_down) {
        if let Err(save_error) = settings.set_int(key, *draft) {
            *error = Some(format!("Could not save settings: {save_error}"));
        } else {
            *error = None;
        }
    }
}

fn settings_toggle(
    ui: &mut egui::Ui,
    settings: &mut SettingsDocument,
    error: &mut Option<String>,
    label: &str,
    key: &str,
    default: bool,
) {
    let mut value = settings.bool_value(key, default);
    let response = ui.add_enabled(
        settings.is_writable(),
        egui::Checkbox::new(&mut value, label),
    );
    if response.changed() {
        if let Err(save_error) = settings.set_bool(key, value) {
            *error = Some(format!("Could not save settings: {save_error}"));
        } else {
            *error = None;
        }
    }
}

fn card(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(18))
        .show(ui, contents);
}

fn warning_card(ui: &mut egui::Ui, message: &str) {
    egui::Frame::new()
        .fill(Color32::from_rgb(57, 43, 21))
        .stroke(Stroke::new(1.0, Color32::from_rgb(138, 102, 32)))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.label(RichText::new(message).color(Color32::from_rgb(255, 221, 146)));
        });
}

fn section_title(ui: &mut egui::Ui, label: &str) {
    ui.label(
        RichText::new(label)
            .size(14.0)
            .strong()
            .color(Color32::WHITE),
    );
}

fn status_pill(ui: &mut egui::Ui, label: &str) {
    egui::Frame::new()
        .fill(Color32::from_rgb(41, 47, 53))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(11.0).color(MUTED));
        });
}

fn configure_theme(context: &egui::Context) {
    context.set_theme(egui::Theme::Dark);
    context.global_style_mut(|style| {
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BACKGROUND;
        style.visuals.window_fill = CARD;
        style.visuals.widgets.noninteractive.bg_fill = CARD;
        style.visuals.widgets.noninteractive.fg_stroke.color = Color32::WHITE;
        style.visuals.widgets.inactive.bg_fill = CARD;
        style.visuals.widgets.inactive.fg_stroke.color = Color32::from_rgb(218, 226, 233);
        style.visuals.widgets.hovered.bg_fill = CARD_HOVER;
        style.visuals.widgets.hovered.fg_stroke.color = ACCENT;
        style.visuals.widgets.active.bg_fill = Color32::from_rgb(74, 62, 19);
        style.visuals.selection.bg_fill = Color32::from_rgb(91, 75, 14);
        style.visuals.selection.stroke.color = ACCENT;
        style.visuals.hyperlink_color = ACCENT;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::accesskit::Toggled;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use std::fs;

    #[test]
    fn navigation_switches_to_native_pages() {
        let mut harness = Harness::new_ui_state(render_ui, UiState::default());
        harness.get_by_label("Clips").click();
        harness.run();
        assert_eq!(harness.state().page, Page::Clips);

        harness.get_by_label("Video editor").click();
        harness.run();
        assert_eq!(harness.state().page, Page::Editor);
    }

    #[test]
    fn replay_page_reports_runtime_status_without_claiming_recording() {
        let harness = Harness::new_ui_state(render_ui, UiState::default());
        harness.get_by_label("OBS runtime has not been started");
        harness.get_by_label("Retry OBS startup");
        harness.get_by_label("Windows capture uses the primary display, your saved resolution and frame rate, default desktop audio when OBS exposes it, and MP4 output. Buffer mode can save recent footage. Game/window sources, selected devices, and hardware encoders are still in progress.");
    }

    #[test]
    fn editor_exposes_accessible_playback_and_track_controls() {
        let state = UiState {
            page: Page::Editor,
            ..UiState::default()
        };
        let harness = Harness::new_ui_state(render_ui, state);
        harness.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Saved media");
        harness.get_by_role_and_label(egui::accesskit::Role::Slider, "Position");
        harness.get_by_role_and_label(egui::accesskit::Role::Slider, "Playback speed");
        harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Audio track 1 ID:");
        harness.get_by_role_and_label(egui::accesskit::Role::Slider, "Audio track 1 gain");
        harness.get_by_role_and_label(egui::accesskit::Role::SpinButton, "Audio track 2 ID:");
        harness.get_by_role_and_label(egui::accesskit::Role::Slider, "Audio track 2 gain");
        harness.get_by_role_and_label(egui::accesskit::Role::Button, "Apply audio mix");
    }

    #[test]
    fn clips_page_shows_existing_segra_metadata() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let cache = directory.path().join("cache");
        let metadata_folder = cache.join("metadata").join("Clips");
        fs::create_dir_all(&metadata_folder).expect("metadata folder");
        let video = directory.path().join("frag.mp4");
        fs::write(&video, b"test video").expect("video fixture");
        fs::write(
            metadata_folder.join("clip-a.json"),
            serde_json::to_vec(&serde_json::json!({
                "Id": "clip-a",
                "Type": "Clip",
                "Title": "Frag",
                "Game": "Example Game",
                "FileName": "frag",
                "FilePath": video.to_string_lossy(),
                "Duration": "00:00:12.5000000"
            }))
            .expect("encode metadata"),
        )
        .expect("metadata file");
        let settings_path = directory.path().join("settings.json");
        fs::write(
            &settings_path,
            serde_json::to_vec(&serde_json::json!({
                "cacheFolder": cache.to_string_lossy()
            }))
            .expect("encode settings"),
        )
        .expect("settings file");

        let mut state = UiState::new(SettingsDocument::load_from_path(settings_path));
        state.page = Page::Clips;
        let mut harness = Harness::new_ui_state(render_ui, state);
        harness.run();

        harness.get_by_label("Frag");
        harness.get_by_label("Example Game · frag");
        assert_eq!(
            harness.state().media_library.items(MediaKind::Clip).count(),
            1
        );
    }

    #[test]
    fn settings_checkbox_persists_without_removing_unrecognized_keys() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"futureSetting":{"enabled":true},"receiveBetaUpdates":false}"#,
        )
        .expect("write settings fixture");
        let settings = SettingsDocument::load_from_path(&path);
        let mut harness = Harness::new_ui_state(render_ui, UiState::new(settings));
        harness.get_by_label("Settings").click();
        harness.run();

        assert_eq!(
            harness
                .get_by_label("Receive beta updates")
                .accesskit_node()
                .toggled(),
            Some(Toggled::False)
        );
        harness.get_by_label("Receive beta updates").click();
        harness.run();

        assert!(
            harness
                .state()
                .settings
                .bool_value("receiveBetaUpdates", false)
        );
        let written: serde_json::Value =
            serde_json::from_slice(&fs::read(path).expect("read saved settings"))
                .expect("parse saved settings");
        assert_eq!(written["futureSetting"]["enabled"], true);
        assert_eq!(written["receiveBetaUpdates"], true);
    }

    #[test]
    fn settings_page_exposes_native_recording_and_replay_preferences() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"recordingMode":"Buffer","replayBufferDuration":45,"replayBufferMaxSize":1500,"alwaysOnReplayBuffer":false}"#,
        )
        .expect("write settings fixture");
        let settings = SettingsDocument::load_from_path(&path);
        let mut harness = Harness::new_ui_state(render_ui, UiState::new(settings));
        harness.get_by_label("Settings").click();
        harness.run();

        harness.get_by_role_and_label(egui::accesskit::Role::ComboBox, "Recording mode");
        assert_eq!(
            harness.state().settings.string_value("recordingMode"),
            Some("Buffer")
        );
        harness.get_by_role_and_label(
            egui::accesskit::Role::Slider,
            "Replay buffer duration (seconds)",
        );
        harness.get_by_role_and_label(egui::accesskit::Role::Slider, "Replay buffer max size (MB)");
        assert_eq!(
            harness
                .get_by_label("Always-on replay buffer")
                .accesskit_node()
                .toggled(),
            Some(Toggled::False)
        );
    }
}
