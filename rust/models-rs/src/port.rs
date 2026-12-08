//! Rust port of the bridgeable message predicates from `src/Models/`.

#![forbid(unsafe_code)]

use serde_json::Value;

fn is_message_method(message: Value, method: &str) -> Result<bool, String> {
    if message.is_null() || crate::js::is_undefined(&message) {
        let kind = if message.is_null() {
            "null"
        } else {
            "undefined"
        };
        return Err(format!(
            "TypeError: Cannot read properties of {kind} (reading 'method')"
        ));
    }
    Ok(message.get("method").and_then(Value::as_str) == Some(method))
}

/// Whether this message is `UpdateProgress`.
pub fn is_update_progress_message(message: Value) -> Result<bool, String> {
    is_message_method(message, "UpdateProgress")
}

/// Whether this message is `ReleaseNotes`.
pub fn is_release_notes_message(message: Value) -> Result<bool, String> {
    is_message_method(message, "ReleaseNotes")
}

/// Whether this message is `ShowReleaseNotes`.
pub fn is_show_release_notes_message(message: Value) -> Result<bool, String> {
    is_message_method(message, "ShowReleaseNotes")
}

/// Whether this message is `ShowModal`.
pub fn is_show_modal_message(message: Value) -> Result<bool, String> {
    is_message_method(message, "ShowModal")
}

/// Whether this message is `SelectedGameExecutable`.
pub fn is_selected_game_executable_message(message: Value) -> Result<bool, String> {
    is_message_method(message, "SelectedGameExecutable")
}

/// Whether this message is `StorageWarning`.
pub fn is_storage_warning_message(message: Value) -> Result<bool, String> {
    is_message_method(message, "StorageWarning")
}

/// Whether this message is `RecoveryPrompt`.
pub fn is_recovery_prompt_message(message: Value) -> Result<bool, String> {
    is_message_method(message, "RecoveryPrompt")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_all_seven_protocol_names() {
        assert_eq!(
            is_update_progress_message(json!({"method":"UpdateProgress"})),
            Ok(true)
        );
        assert_eq!(
            is_release_notes_message(json!({"method":"ReleaseNotes"})),
            Ok(true)
        );
        assert_eq!(
            is_show_release_notes_message(json!({"method":"ShowReleaseNotes"})),
            Ok(true)
        );
        assert_eq!(
            is_show_modal_message(json!({"method":"ShowModal"})),
            Ok(true)
        );
        assert_eq!(
            is_selected_game_executable_message(json!({"method":"SelectedGameExecutable"})),
            Ok(true)
        );
        assert_eq!(
            is_storage_warning_message(json!({"method":"StorageWarning"})),
            Ok(true)
        );
        assert_eq!(
            is_recovery_prompt_message(json!({"method":"RecoveryPrompt"})),
            Ok(true)
        );
    }

    #[test]
    fn requires_an_exact_method_string() {
        assert_eq!(
            is_update_progress_message(json!({"method":"updateProgress"})),
            Ok(false)
        );
        assert_eq!(
            is_release_notes_message(json!({"method":"Other"})),
            Ok(false)
        );
        assert_eq!(
            is_show_release_notes_message(json!({"method":null})),
            Ok(false)
        );
        assert_eq!(is_show_modal_message(json!({"method":3})), Ok(false));
        assert_eq!(is_selected_game_executable_message(json!({})), Ok(false));
        assert_eq!(
            is_storage_warning_message(json!("StorageWarning")),
            Ok(false)
        );
        assert_eq!(
            is_recovery_prompt_message(json!(["RecoveryPrompt"])),
            Ok(false)
        );
    }

    #[test]
    fn ignores_the_message_payload() {
        assert_eq!(
            is_update_progress_message(json!({"method":"UpdateProgress","parameters":null})),
            Ok(true)
        );
        assert_eq!(
            is_show_modal_message(
                json!({"method":"ShowModal","parameters":{"nested":[1,true,"x"]}})
            ),
            Ok(true)
        );
        assert_eq!(
            is_recovery_prompt_message(json!({"method":"RecoveryPrompt","parameters":""})),
            Ok(true)
        );
    }

    #[test]
    fn throws_type_error_for_null_and_undefined() {
        let null = is_show_modal_message(Value::Null).unwrap_err();
        let undefined = is_recovery_prompt_message(crate::js::undefined()).unwrap_err();
        assert!(null.starts_with("TypeError:"));
        assert!(null.contains("null"));
        assert!(undefined.starts_with("TypeError:"));
        assert!(undefined.contains("undefined"));
    }
}
