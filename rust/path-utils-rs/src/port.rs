//! The Rust port of `Backend/Shared/PathUtils.cs`.
//!
//! Replace each `unimplemented!` with the port of the source function. Return `Err` where
//! the source throws or raises: the caller gets an error there too. After changing a
//! signature, run `rust-anything refresh` to regenerate the bindings. `rust-anything diff` checks
//! behavior against what the source recorded.

#![forbid(unsafe_code)]

/// Port of `Normalize` (`Backend/Shared/PathUtils.cs:8`).
pub fn normalize(path: String) -> Result<String, String> {
    Ok(path.replace('\\', "/"))
}

/// Port of `NormalizeOrNull` (`Backend/Shared/PathUtils.cs:13`).
pub fn normalize_or_null(path: Option<String>) -> Result<Option<String>, String> {
    Ok(path.map(|value| value.replace('\\', "/")))
}

#[cfg(test)]
mod tests {
    use super::{normalize, normalize_or_null};

    #[test]
    fn normalize_replaces_windows_separators_and_preserves_empty_paths() {
        assert_eq!(
            normalize(r"C:\Games\Segra".to_owned()),
            Ok("C:/Games/Segra".to_owned())
        );
        assert_eq!(normalize(String::new()), Ok(String::new()));
    }

    #[test]
    fn normalize_or_null_preserves_null_and_normalizes_values() {
        assert_eq!(normalize_or_null(None), Ok(None));
        assert_eq!(
            normalize_or_null(Some(r"D:\Clips\latest.mp4".to_owned())),
            Ok(Some("D:/Clips/latest.mp4".to_owned()))
        );
    }
}
