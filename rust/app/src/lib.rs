mod settings;
mod ui;

pub use settings::{SettingsDocument, app_settings_path};
pub use ui::{Page, SegraApp, UiState, render_ui};
