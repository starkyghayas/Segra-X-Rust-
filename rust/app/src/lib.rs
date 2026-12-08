mod media_library;
mod platform;
mod settings;
mod ui;

pub use media_library::{MediaItem, MediaKind, MediaLibrary};
pub use platform::power::PowerEvent;
pub use settings::{SettingsDocument, app_settings_path};
pub use ui::{Page, SegraApp, UiState, render_ui};
