use atomicwrites::{AllowOverwrite, AtomicFile};
use serde_json::{Map, Value};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A compatibility-preserving view of settings.json.
///
/// Segra has a broad settings schema that is still being ported. Keeping the file as a JSON
/// object means this milestone can edit a small set of known properties without discarding
/// settings owned by later migration units.
#[derive(Debug, Clone)]
pub struct SettingsDocument {
    path: PathBuf,
    values: Map<String, Value>,
    writable: bool,
    load_warning: Option<String>,
}

impl SettingsDocument {
    pub fn load() -> Self {
        Self::load_from_path(app_settings_path())
    }

    pub fn load_from_path(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let backup = backup_path(&path);
        match read_object(&path) {
            Ok(Some(values)) => Self {
                path,
                values,
                writable: true,
                load_warning: None,
            },
            Ok(None) => match read_object(&backup) {
                Ok(Some(values)) => Self {
                    path,
                    values,
                    writable: true,
                    load_warning: Some("Settings were restored from the backup file.".to_owned()),
                },
                Ok(None) => Self::empty(path, true, None),
                Err(error) => Self::empty(
                    path,
                    false,
                    Some(format!("Could not read the settings backup: {error}")),
                ),
            },
            Err(primary_error) => match read_object(&backup) {
                Ok(Some(values)) => Self {
                    path,
                    values,
                    writable: true,
                    load_warning: Some(format!(
                        "The settings file could not be read; values were restored from its backup: {primary_error}"
                    )),
                },
                Ok(None) => Self::empty(
                    path,
                    false,
                    Some(format!(
                        "Could not read settings; file was left untouched: {primary_error}"
                    )),
                ),
                Err(backup_error) => Self::empty(
                    path,
                    false,
                    Some(format!(
                        "Could not read settings or backup; both files were left untouched. Settings: {primary_error}; backup: {backup_error}"
                    )),
                ),
            },
        }
    }

    fn empty(path: PathBuf, writable: bool, load_warning: Option<String>) -> Self {
        Self {
            path,
            values: Map::new(),
            writable,
            load_warning,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load_warning(&self) -> Option<&str> {
        self.load_warning.as_deref()
    }

    pub fn is_writable(&self) -> bool {
        self.writable
    }

    pub fn bool_value(&self, key: &str, default: bool) -> bool {
        self.values
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    pub fn int_value(&self, key: &str, default: i64) -> i64 {
        self.values
            .get(key)
            .and_then(Value::as_i64)
            .unwrap_or(default)
    }

    pub fn string_value(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Value::as_str)
    }

    pub fn set_bool(&mut self, key: &str, value: bool) -> io::Result<()> {
        self.set_value(key, Value::Bool(value))
    }

    pub fn set_int(&mut self, key: &str, value: i64) -> io::Result<()> {
        self.set_value(key, Value::Number(value.into()))
    }

    pub fn set_string(&mut self, key: &str, value: impl Into<String>) -> io::Result<()> {
        self.set_value(key, Value::String(value.into()))
    }

    fn set_value(&mut self, key: &str, value: Value) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "settings are read-only because neither the settings file nor its backup was usable",
            ));
        }

        if self.values.get(key) == Some(&value) {
            return Ok(());
        }

        let previous = self.values.insert(key.to_owned(), value);
        if let Err(error) = self.save() {
            match previous {
                Some(previous) => {
                    self.values.insert(key.to_owned(), previous);
                }
                None => {
                    self.values.remove(key);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn save(&self) -> io::Result<()> {
        if !self.writable {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "settings are read-only because neither the settings file nor its backup was usable",
            ));
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }

        // Preserve a usable prior file as the same `.bak` recovery point as the C# service.
        if self.path.exists() && read_object(&self.path).is_ok_and(|current| current.is_some()) {
            let backup = backup_path(&self.path);
            AtomicFile::new(&backup, AllowOverwrite)
                .write(|file| {
                    let mut current = fs::File::open(&self.path)?;
                    io::copy(&mut current, file)?;
                    Ok::<_, io::Error>(())
                })
                .map_err(io::Error::from)?;
        }

        let encoded = serde_json::to_vec_pretty(&Value::Object(self.values.clone()))
            .map_err(io::Error::other)?;
        AtomicFile::new(&self.path, AllowOverwrite)
            .write(|file| file.write_all(&encoded))
            .map_err(io::Error::from)
    }
}

fn read_object(path: &Path) -> io::Result<Option<Map<String, Value>>> {
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let value: Value = json5::from_str(&source).map_err(io::Error::other)?;
    match value {
        Value::Object(mut values) => {
            // The C# Settings model normalizes these paths when JSON is loaded. Keep that
            // behavior so saving an unrelated preference does not preserve legacy slashes.
            for key in ["contentFolder", "cacheFolder"] {
                if let Some(Value::String(path)) = values.get_mut(key) {
                    *path =
                        path_utils_rs::port::normalize(path.clone()).map_err(io::Error::other)?;
                }
            }
            Ok(Some(values))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "settings root must be an object",
        )),
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

pub fn app_settings_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);

    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));

    base.unwrap_or_else(|| PathBuf::from("."))
        .join("Segra")
        .join("settings.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_keep_unknown_properties_and_accept_csharp_json_extensions() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            "{ // C# loader accepts comments and trailing commas\n  receiveBetaUpdates: false,\n  futureSetting: { mode: 'preserve' },\n}\n",
        )
        .expect("write settings fixture");

        let mut settings = SettingsDocument::load_from_path(&path);
        assert!(!settings.bool_value("receiveBetaUpdates", true));
        settings
            .set_bool("receiveBetaUpdates", true)
            .expect("save setting");

        let reloaded = SettingsDocument::load_from_path(&path);
        assert!(reloaded.bool_value("receiveBetaUpdates", false));
        assert_eq!(
            reloaded.values.get("futureSetting"),
            Some(&serde_json::json!({ "mode": "preserve" }))
        );
        assert!(path.with_file_name("settings.json.bak").exists());
    }

    #[test]
    fn writes_native_recording_preferences_without_dropping_unknown_keys() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{"recordingMode":"Buffer","replayBufferDuration":45,"futureSetting":"kept"}"#,
        )
        .expect("write settings fixture");

        let mut settings = SettingsDocument::load_from_path(&path);
        assert_eq!(settings.string_value("recordingMode"), Some("Buffer"));
        assert_eq!(settings.int_value("replayBufferDuration", 30), 45);
        settings
            .set_string("recordingMode", "Hybrid")
            .expect("save recording mode");
        settings
            .set_int("replayBufferDuration", 120)
            .expect("save buffer duration");

        let reloaded = SettingsDocument::load_from_path(path);
        assert_eq!(reloaded.string_value("recordingMode"), Some("Hybrid"));
        assert_eq!(reloaded.int_value("replayBufferDuration", 30), 120);
        assert_eq!(reloaded.string_value("futureSetting"), Some("kept"));
    }

    #[test]
    fn corrupt_settings_are_not_overwritten_without_a_valid_backup() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("settings.json");
        fs::write(&path, "this is not json").expect("write corrupt settings");

        let settings = SettingsDocument::load_from_path(&path);
        assert!(!settings.is_writable());
        assert!(settings.load_warning().is_some());
        assert_eq!(
            fs::read_to_string(path).expect("read original"),
            "this is not json"
        );
    }

    #[test]
    fn legacy_windows_settings_paths_are_normalized_on_load() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("settings.json");
        fs::write(
            &path,
            r#"{ contentFolder: 'C:\\Recordings\\Segra', cacheFolder: 'D:\\Segra' }"#,
        )
        .expect("write settings fixture");

        let settings = SettingsDocument::load_from_path(&path);
        assert_eq!(
            settings.values.get("contentFolder"),
            Some(&Value::String("C:/Recordings/Segra".to_owned()))
        );
        assert_eq!(
            settings.values.get("cacheFolder"),
            Some(&Value::String("D:/Segra".to_owned()))
        );
    }
}
