use crate::SettingsDocument;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Session,
    Buffer,
    Clip,
    Highlight,
}

impl MediaKind {
    const ALL: [Self; 4] = [Self::Session, Self::Buffer, Self::Clip, Self::Highlight];

    const fn folder(self) -> &'static str {
        match self {
            Self::Session => "Full Sessions",
            Self::Buffer => "Replay Buffers",
            Self::Clip => "Clips",
            Self::Highlight => "Highlights",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Buffer => "replay buffer",
            Self::Clip => "clip",
            Self::Highlight => "highlight",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaItem {
    pub id: String,
    pub kind: MediaKind,
    pub title: String,
    pub game: String,
    pub file_name: String,
    pub file_path: PathBuf,
    pub duration: String,
    created_at: String,
}

#[derive(Debug, Default)]
pub struct MediaLibrary {
    items: Vec<MediaItem>,
    skipped_entries: usize,
}

impl MediaLibrary {
    /// Reads Segra's existing metadata folders without modifying media or metadata files.
    pub fn load(settings: &SettingsDocument) -> Self {
        let cache_folder = settings
            .string_value("cacheFolder")
            .map(PathBuf::from)
            .or_else(|| settings.path().parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));

        let mut library = Self::default();
        for kind in MediaKind::ALL {
            let folder = cache_folder.join("metadata").join(kind.folder());
            let entries = match fs::read_dir(folder) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => {
                    library.skipped_entries += 1;
                    continue;
                }
            };

            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(_) => {
                        library.skipped_entries += 1;
                        continue;
                    }
                };
                let file_name = entry.file_name();
                let name = file_name.to_string_lossy();
                if name.starts_with('.') || entry.path().extension().is_none_or(|ext| ext != "json")
                {
                    continue;
                }

                match read_item(&entry.path(), kind) {
                    Ok(Some(item)) => library.items.push(item),
                    Ok(None) => library.skipped_entries += 1,
                    Err(_) => library.skipped_entries += 1,
                }
            }
        }

        library.items.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.game.cmp(&right.game))
                .then_with(|| left.title.cmp(&right.title))
                .then_with(|| left.file_name.cmp(&right.file_name))
        });
        library
    }

    pub fn items(&self, kind: MediaKind) -> impl Iterator<Item = &MediaItem> {
        self.items.iter().filter(move |item| item.kind == kind)
    }

    pub fn skipped_entries(&self) -> usize {
        self.skipped_entries
    }
}

fn read_item(
    path: &Path,
    kind: MediaKind,
) -> Result<Option<MediaItem>, Box<dyn std::error::Error>> {
    let bytes = fs::read(path)?;
    let document: Value = serde_json::from_slice(&bytes)?;
    let Some(object) = document.as_object() else {
        return Ok(None);
    };
    let Some(raw_path) = field(object, "FilePath", "filePath").and_then(Value::as_str) else {
        return Ok(None);
    };
    let normalized_path =
        path_utils_rs::port::normalize(raw_path.to_owned()).map_err(std::io::Error::other)?;
    let file_path = PathBuf::from(normalized_path);
    if !file_path.is_file() {
        return Ok(None);
    }

    Ok(Some(MediaItem {
        id: string_field(object, "Id", "id").unwrap_or_default(),
        kind,
        title: string_field(object, "Title", "title").unwrap_or_default(),
        game: string_field(object, "Game", "game").unwrap_or_default(),
        file_name: string_field(object, "FileName", "fileName")
            .or_else(|| {
                file_path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
            })
            .unwrap_or_default(),
        file_path,
        duration: string_field(object, "Duration", "duration").unwrap_or_default(),
        created_at: string_field(object, "CreatedAt", "createdAt").unwrap_or_default(),
    }))
}

fn field<'a>(
    object: &'a serde_json::Map<String, Value>,
    pascal: &str,
    camel: &str,
) -> Option<&'a Value> {
    object.get(pascal).or_else(|| object.get(camel))
}

fn string_field(
    object: &serde_json::Map<String, Value>,
    pascal: &str,
    camel: &str,
) -> Option<String> {
    field(object, pascal, camel)
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{MediaKind, MediaLibrary};
    use crate::SettingsDocument;
    use serde_json::json;
    use std::fs;

    #[test]
    fn loads_legacy_clip_metadata_and_skips_hidden_invalid_or_missing_media() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let cache = directory.path().join("cache");
        let metadata_folder = cache.join("metadata").join("Clips");
        fs::create_dir_all(&metadata_folder).expect("metadata folder");
        let video = directory.path().join("frag.mp4");
        fs::write(&video, b"test video").expect("video fixture");
        let older_video = directory.path().join("older.mp4");
        fs::write(&older_video, b"older test video").expect("older video fixture");

        let legacy_video_path = video.to_string_lossy().replace('/', "\\");
        fs::write(
            metadata_folder.join("clip-a.json"),
            serde_json::to_vec(&json!({
                "Id": "clip-a",
                "Type": "Clip",
                "Title": "Frag",
                "Game": "Example Game",
                "FileName": "frag",
                "FilePath": legacy_video_path,
                "Duration": "00:00:12.5000000",
                "CreatedAt": "2024-06-01T12:00:00"
            }))
            .expect("encode metadata"),
        )
        .expect("metadata file");
        fs::write(
            metadata_folder.join("clip-b.json"),
            serde_json::to_vec(&json!({
                "Id": "clip-b",
                "Type": "Clip",
                "Title": "Older",
                "Game": "Example Game",
                "FileName": "older",
                "FilePath": older_video,
                "Duration": "00:00:08",
                "CreatedAt": "2024-05-31T12:00:00"
            }))
            .expect("encode older metadata"),
        )
        .expect("older metadata file");
        fs::write(metadata_folder.join(".hidden.json"), "{}").expect("hidden metadata");
        fs::write(metadata_folder.join("broken.json"), "not json").expect("broken metadata");
        fs::write(
            metadata_folder.join("missing.json"),
            serde_json::to_vec(&json!({ "FilePath": "missing.mp4" }))
                .expect("encode missing metadata"),
        )
        .expect("missing metadata file");

        let settings_path = directory.path().join("settings.json");
        let legacy_cache = cache.to_string_lossy().replace('/', "\\");
        fs::write(
            &settings_path,
            serde_json::to_vec(&json!({ "cacheFolder": legacy_cache })).expect("encode settings"),
        )
        .expect("settings file");
        let settings = SettingsDocument::load_from_path(settings_path);

        let library = MediaLibrary::load(&settings);
        let clips = library.items(MediaKind::Clip).collect::<Vec<_>>();
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].id, "clip-a");
        assert_eq!(clips[0].title, "Frag");
        assert_eq!(clips[0].game, "Example Game");
        assert_eq!(clips[0].file_path, video);
        assert_eq!(clips[1].id, "clip-b");
        assert_eq!(library.skipped_entries(), 2);
    }
}
