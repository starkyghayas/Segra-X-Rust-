//! JS bindings for `src/Models/`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use napi_derive::napi;

pub mod js;
pub mod port;
pub mod wire;

#[allow(unused_imports)]
use serde_json::Value;

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

#[allow(dead_code)]
fn run<T>(f: impl FnOnce() -> Result<T, String>) -> napi::Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result.map_err(napi::Error::from_reason),
        Err(payload) => Err(napi::Error::from_reason(format!(
            "Rust panic: {}",
            panic_message(&*payload)
        ))),
    }
}

/// `isUpdateProgressMessage`.
#[napi(js_name = "isUpdateProgressMessage")]
pub fn is_update_progress_message(message: String) -> napi::Result<bool> {
    run(move || {
        let message = crate::js::from_json(&message)?;
        let out = port::is_update_progress_message(message)?;
        Ok(out)
    })
}

/// `isReleaseNotesMessage`.
#[napi(js_name = "isReleaseNotesMessage")]
pub fn is_release_notes_message(message: String) -> napi::Result<bool> {
    run(move || {
        let message = crate::js::from_json(&message)?;
        let out = port::is_release_notes_message(message)?;
        Ok(out)
    })
}

/// `isShowReleaseNotesMessage`.
#[napi(js_name = "isShowReleaseNotesMessage")]
pub fn is_show_release_notes_message(message: String) -> napi::Result<bool> {
    run(move || {
        let message = crate::js::from_json(&message)?;
        let out = port::is_show_release_notes_message(message)?;
        Ok(out)
    })
}

/// `isShowModalMessage`.
#[napi(js_name = "isShowModalMessage")]
pub fn is_show_modal_message(message: String) -> napi::Result<bool> {
    run(move || {
        let message = crate::js::from_json(&message)?;
        let out = port::is_show_modal_message(message)?;
        Ok(out)
    })
}

/// `isSelectedGameExecutableMessage`.
#[napi(js_name = "isSelectedGameExecutableMessage")]
pub fn is_selected_game_executable_message(message: String) -> napi::Result<bool> {
    run(move || {
        let message = crate::js::from_json(&message)?;
        let out = port::is_selected_game_executable_message(message)?;
        Ok(out)
    })
}

/// `isStorageWarningMessage`.
#[napi(js_name = "isStorageWarningMessage")]
pub fn is_storage_warning_message(message: String) -> napi::Result<bool> {
    run(move || {
        let message = crate::js::from_json(&message)?;
        let out = port::is_storage_warning_message(message)?;
        Ok(out)
    })
}

/// `isRecoveryPromptMessage`.
#[napi(js_name = "isRecoveryPromptMessage")]
pub fn is_recovery_prompt_message(message: String) -> napi::Result<bool> {
    run(move || {
        let message = crate::js::from_json(&message)?;
        let out = port::is_recovery_prompt_message(message)?;
        Ok(out)
    })
}

// ---- the binary wire ------------------------------------------------------------------------

type WireBuffers = (
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint32Array,
);

thread_local! {
    static WIRE: std::cell::RefCell<Option<WireBuffers>> = const { std::cell::RefCell::new(None) };
    static PENDING: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Registers the argument, result and argument-length buffers `index.cjs` uses.
#[napi(js_name = "rustAnythingWireInit")]
pub fn rust_anything_wire_init(
    input: napi::bindgen_prelude::Uint8Array,
    output: napi::bindgen_prelude::Uint8Array,
    mut len: napi::bindgen_prelude::Uint32Array,
) {
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        if let Some((_, _, old)) = w.as_mut() {
            // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
            let old = unsafe { old.as_mut() };
            if let Some(owner) = old.get_mut(1) {
                *owner = 0;
            }
        }
        // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
        if let Some(owner) = unsafe { len.as_mut() }.get_mut(1) {
            *owner = 1;
        }
        *w = Some((input, output, len));
    });
}

/// Copies a result that did not fit into the (now larger) result buffer.
#[napi(js_name = "rustAnythingWireFlush")]
pub fn rust_anything_wire_flush() -> f64 {
    let bytes = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        let Some((_, output, _)) = w.as_mut() else {
            return -1.0;
        };
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        n as f64
    })
}

/// Reads the argument bytes (`wLen[0]` of them), runs `f`, and writes its result; a negative
/// return is the size of a result that did not fit, kept for `rustAnythingWireFlush`.
fn wire_io(
    f: impl FnOnce(&mut wire::Reader, &mut wire::Writer) -> Result<(), String>,
) -> napi::Result<f64> {
    WIRE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some((input, output, len)) = guard.as_mut() else {
            return Err(napi::Error::from_reason(
                "rust-anything: the wire buffers are not registered",
            ));
        };
        let len = (len.first().copied().unwrap_or(0) as usize).min(input.len());
        let mut w = wire::Writer(SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut())));
        w.0.clear();
        let result = run(|| f(&mut wire::Reader::new(&input[..len]), &mut w));
        let keep = |w: wire::Writer| SCRATCH.with(|s| *s.borrow_mut() = w.0);
        match result {
            // A result of another shape than the TS type: JS runs the call through JSON.
            Err(e) if e.reason.starts_with(wire::MISMATCH) => {
                keep(w);
                return Ok(f64::NAN);
            }
            Err(e) => {
                keep(w);
                let mut m = wire::Writer::default();
                m.string16(&e.reason);
                // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
                let out = unsafe { output.as_mut() };
                if m.0.len() > out.len() {
                    return Err(e);
                }
                out[..m.0.len()].copy_from_slice(&m.0);
                return Ok(f64::INFINITY);
            }
            Ok(()) => {}
        }
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = w.0.len();
        if n > out.len() {
            PENDING.with(|p| *p.borrow_mut() = w.0);
            return Ok(-(n as f64));
        }
        out[..n].copy_from_slice(&w.0);
        keep(w);
        Ok(n as f64)
    })
}

static S_IS_UPDATE_PROGRESS_MESSAGE_0: wire::Schema = wire::Schema::Dyn;

/// `isUpdateProgressMessage` over the binary wire.
#[napi(js_name = "isUpdateProgressMessageWire")]
pub fn is_update_progress_message_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let message: serde_json::Value = wire::read_value(r, &S_IS_UPDATE_PROGRESS_MESSAGE_0)?;
        let out = &port::is_update_progress_message(message)?;
        w.bool(*out);
        Ok(())
    })
}

static S_IS_RELEASE_NOTES_MESSAGE_0: wire::Schema = wire::Schema::Dyn;

/// `isReleaseNotesMessage` over the binary wire.
#[napi(js_name = "isReleaseNotesMessageWire")]
pub fn is_release_notes_message_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let message: serde_json::Value = wire::read_value(r, &S_IS_RELEASE_NOTES_MESSAGE_0)?;
        let out = &port::is_release_notes_message(message)?;
        w.bool(*out);
        Ok(())
    })
}

static S_IS_SHOW_RELEASE_NOTES_MESSAGE_0: wire::Schema = wire::Schema::Dyn;

/// `isShowReleaseNotesMessage` over the binary wire.
#[napi(js_name = "isShowReleaseNotesMessageWire")]
pub fn is_show_release_notes_message_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let message: serde_json::Value = wire::read_value(r, &S_IS_SHOW_RELEASE_NOTES_MESSAGE_0)?;
        let out = &port::is_show_release_notes_message(message)?;
        w.bool(*out);
        Ok(())
    })
}

static S_IS_SHOW_MODAL_MESSAGE_0: wire::Schema = wire::Schema::Dyn;

/// `isShowModalMessage` over the binary wire.
#[napi(js_name = "isShowModalMessageWire")]
pub fn is_show_modal_message_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let message: serde_json::Value = wire::read_value(r, &S_IS_SHOW_MODAL_MESSAGE_0)?;
        let out = &port::is_show_modal_message(message)?;
        w.bool(*out);
        Ok(())
    })
}

static S_IS_SELECTED_GAME_EXECUTABLE_MESSAGE_0: wire::Schema = wire::Schema::Dyn;

/// `isSelectedGameExecutableMessage` over the binary wire.
#[napi(js_name = "isSelectedGameExecutableMessageWire")]
pub fn is_selected_game_executable_message_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let message: serde_json::Value =
            wire::read_value(r, &S_IS_SELECTED_GAME_EXECUTABLE_MESSAGE_0)?;
        let out = &port::is_selected_game_executable_message(message)?;
        w.bool(*out);
        Ok(())
    })
}

static S_IS_STORAGE_WARNING_MESSAGE_0: wire::Schema = wire::Schema::Dyn;

/// `isStorageWarningMessage` over the binary wire.
#[napi(js_name = "isStorageWarningMessageWire")]
pub fn is_storage_warning_message_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let message: serde_json::Value = wire::read_value(r, &S_IS_STORAGE_WARNING_MESSAGE_0)?;
        let out = &port::is_storage_warning_message(message)?;
        w.bool(*out);
        Ok(())
    })
}

static S_IS_RECOVERY_PROMPT_MESSAGE_0: wire::Schema = wire::Schema::Dyn;

/// `isRecoveryPromptMessage` over the binary wire.
#[napi(js_name = "isRecoveryPromptMessageWire")]
pub fn is_recovery_prompt_message_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let message: serde_json::Value = wire::read_value(r, &S_IS_RECOVERY_PROMPT_MESSAGE_0)?;
        let out = &port::is_recovery_prompt_message(message)?;
        w.bool(*out);
        Ok(())
    })
}
