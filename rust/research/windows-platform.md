# Windows platform layer research

## Scope inspected

Segra's Windows implementation is broader than a set of P/Invoke declarations. It includes
Core Audio endpoint discovery and notifications, WASAPI playback, process/game discovery,
display and HDR enumeration, WinRT OCR and HEVC package installation, power notifications,
tray behavior, file dialogs/clipboard, and an elevated hotkey broker. The port should keep the
existing platform boundary in `Backend/Platform/Windows/WindowsPlatform.cs` conceptually, then
move the Windows implementation behind a Rust `cfg(windows)` module.

The most relevant source files are:

- `Backend/Windows/Audio/AudioDeviceService.cs` and `Backend/Windows/Watchers/AudioDeviceWatcher.cs`
- `Backend/Platform/Windows/WindowsPlatform.cs`
- `Backend/Windows/Display/DisplayConfigService.cs`, `DisplayService.cs`, and `WindowUtils.cs`
- `Backend/Games/GameDetectionService.cs` and `OcrIntegration.cs`
- `Backend/Windows/Power/PowerModeMonitor.cs`, `Backend/Windows/Codecs/HevcExtensionInstaller.cs`
- `Backend/Windows/Input/HotkeyBroker/` and `HotkeyBroker/Segra.Hotkeys/`

## Binding choice

`windows-rs` is Microsoft's Rust-for-Windows project; `windows` and `windows-sys` are two
different packages from that project, not three competing frameworks. The current crates.io
releases inspected for this research are `0.101.0`; both packages declare Rust 1.85 as their
minimum. However, `wasapi` 0.28.0 depends on `windows` 0.62.2 (Rust 1.82) and re-exports a few
types from that version. Use direct `windows = "0.62.2"` if sharing projected types with WASAPI,
or keep each crate's Windows types behind its own boundary when choosing `windows = "0.101"`.
Segra's installed Rust toolchain is newer, but the UI framework may set a higher final MSRV, so do
not commit `rust-version` until all selected crates are reconciled.

| Package | Appropriate use here | Limits |
|---|---|---|
| [`windows`](https://microsoft.github.io/windows-docs-rs/doc/windows/) | Recommended shared binding for projected Win32, COM, and WinRT APIs. It has the surface needed for `Windows.Media.Ocr`, `Windows.Graphics.Imaging`, `Windows.Management.Deployment`, Core Audio COM, WMI COM, DXGI, process APIs, shell APIs, and `WinVerifyTrust`. Enable only the required Cargo features. | Calls crossing the OS boundary still need small, reviewed `unsafe` blocks. Generated types can change between crate versions; pin and update as one unit. |
| [`windows-sys`](https://docs.rs/windows-sys/0.101.0/windows_sys/) | Low-level, C-style Win32 declarations when a small raw ABI binding is specifically preferable. | Does not provide the projected WinRT API needed by OCR/package deployment; its raw pointer/handle signatures are easier to misuse. Avoid mixing its handle types with `windows` for the same subsystem without a clear FFI boundary. |
| [`windows-rs` repository](https://github.com/microsoft/windows-rs) | Source, generator, and project-level documentation for both crates above. | Not a third Cargo dependency. |

**Recommendation:** use `windows` as the default Windows API layer. A distinct `windows-sys`
dependency is optional and should be justified by one isolated API surface, not added preemptively.
The generated `windows` bindings are particularly valuable for the repository's hand-written
display-config unions/structs, COM lifetimes, WinRT OCR, and security APIs.

## Audio devices and playback

The current device list has observable details that a port must preserve:

- capture's default role is `Communications`; output's is `Console`, deliberately matching OBS;
- only active endpoints are listed; the default entry is first and suffixed ` (Default)`;
- default and endpoint IDs are returned unchanged, while friendly names pass through the existing
  vendor-specific cleanup and regular expression; remaining names sort ordinally through .NET's
  `OrderBy` behavior;
- endpoint add/remove/state/default-change callbacks cause Segra to refresh frontend state.

[`wasapi` 0.28.0](https://docs.rs/wasapi/0.28.0/wasapi/) is the closest focused replacement for
NAudio's Windows endpoint work. Its `DeviceEnumerator` exposes active endpoint collections,
default devices by `Direction` and `Role`, device IDs/friendly names, and registration for added,
removed, state, property, and default-device notifications. Its registration guard unregisters
on drop. It also exposes shared-mode render clients suitable for the short notification sound
and streamed float PCM that Segra plays inside its own process. It declares Rust 1.85 MSRV.

[`cpal` 0.18.2](https://docs.rs/cpal/0.18.2/cpal/) is a strong cross-platform stream abstraction
and uses WASAPI on Windows. It is a possible future common trait implementation for Linux and
other targets, but its public host/device traits expose enumeration, default devices, stream
formats, and callbacks without the explicit endpoint-role selection and endpoint hotplug
registration Segra relies on. It should not replace `wasapi` alone for Windows compatibility.
Both inspected versions declare Rust 1.85 MSRV.

**Recommendation:** use `wasapi` for Windows endpoint IDs/roles/notifications and shared-mode
playback. Keep the platform interface small enough that a later Linux backend can implement the
same Segra-level operations with its own native APIs. Do not store WASAPI COM objects in shared
app state; convert them to owned IDs/names and send notifications through a channel.

### Audio traps to characterize

1. `wasapi::DeviceEventCallbacks` runs on a Windows audio-system thread. The crate warns that
   callbacks must return quickly and must not call the same enumerator recursively. Have callbacks
   enqueue a refresh signal instead of enumerating devices inline.
2. Keep `Communications` versus `Console` role selection exactly; `Role::Multimedia` is not an
   equivalent default. A default change does not migrate an already opened WASAPI stream, so the
   stream restart/follow-default policy must match the current code and recorded behavior.
3. Keep device IDs distinct from display labels. Names can be duplicated or localized, and some
   virtual devices (Voicemeeter, Elgato, GoXLR, BEACN, Sonar) intentionally receive special label
   handling.
4. Segra's streamed PCM is played in the Segra process so Windows application-audio capture can
   include it. A replacement that delegates playback to a helper process changes that behavior.
5. Audio hardware tests require real devices or virtual endpoints. The `wasapi` crate documents
   its optional `device-tests` test mode as hardware-dependent (it looks for VB-Cable); CI should
   keep the pure logic/device-mock gate separate from an explicitly provisioned device job.

Primary sources: [WASAPI Rust crate](https://github.com/HEnquist/wasapi-rs), [WASAPI crate API](https://docs.rs/wasapi/0.28.0/wasapi/), [CPAL RustAudio repository](https://github.com/RustAudio/cpal),
[Microsoft MMDevice API](https://learn.microsoft.com/en-us/windows/win32/coreaudio/mmdevice-api),
[endpoint notifications](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-registerendpointnotificationcallback),
and [IAudioClient](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudioclient).

## Process, display, OCR, and device APIs

| Segra behavior | Rust API surface | Porting concerns |
|---|---|---|
| Enumerate process IDs, detect starts/exits, resolve executable paths (including elevated game processes) | `windows::Win32::System::ProcessStatus` (`EnumProcesses`), `windows::Win32::System::Threading` (`OpenProcess`, `QueryFullProcessImageNameW`), and, only where needed, WMI COM | Preserve the one-second poll/snapshot failure behavior, path normalization, access-denied fallbacks, PID reuse handling, and the filters for non-game processes. A failed/empty snapshot must not be interpreted as every process exiting. |
| Enumerate monitors, physical resolution, primary display, and HDR/advanced-color state | `windows::Win32::UI::HiDpi`, `windows::Win32::UI::WindowsAndMessaging`, `windows::Win32::Graphics::Gdi`, `windows::Win32::Devices::Display`, `windows::Win32::Graphics::Dxgi`, including `QueryDisplayConfig`, `DisplayConfigGetDeviceInfo`, `IDXGIOutput6::GetDesc1` | Use the generated `DISPLAYCONFIG_*` types/unions rather than copying manually laid-out structs. Keep monitor path/device ID stable, retry display queries on topology changes/buffer-size errors, and preserve the 1080p fallback currently returned by `GetMaxDisplayHeight`. HDR fields vary by OS build and driver. |
| OCR for game events | `windows::Media::Ocr` and `windows::Graphics::Imaging` projected WinRT interfaces | Preserve user-language-first then `en-US` fallback, crop/scale/grayscale/threshold rules, event cooldowns, and cancellation. WinRT async operations and apartment initialization need a deliberate UI/runtime strategy. |
| HEVC extension installation | `windows::Management::Deployment` projected WinRT APIs | This may prompt, fail for policy/store/license reasons, or require package-deployment capabilities. Keep those outcomes and user-facing messages; do not silently replace with a downloaded codec. |
| Suspend/resume notifications | `windows` Power APIs or one isolated `windows-sys` callback declaration | The existing code expects automatic resume notifications as well as suspend events. Preserve callback lifetime for the process lifetime and perform OBS calls outside any OS callback that may re-enter services. |
| GPU/monitor metadata and process path fallback via WMI | `windows::Win32::System::Wmi` COM interfaces; alternatively evaluate the [`wmi` crate](https://docs.rs/wmi/latest/wmi/) after a separate dependency review | Segra currently asks WMI for a GPU PnP/driver-version tuple, missing monitor friendly names, and process paths that other APIs cannot open. Do not drop these fallbacks without recorded cases and an explicit feature decision. |
| DirectX capability inspection | `windows::Win32::Graphics::Dxgi` and `windows::Win32::Graphics::Direct3D11` (plus DXCore if the code path requires it) | Vortice's typed C# surface is replaced by Microsoft's generated Rust bindings; preserve adapter selection and unsupported-device fallbacks. HDR and high-resolution decisions depend on DXGI adapter/output data, not a generic display crate. |

Microsoft API references: [QueryDisplayConfig](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-querydisplayconfig),
[DisplayConfigGetDeviceInfo](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-displayconfiggetdeviceinfo),
[DXGI output description](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_6/nf-dxgi1_6-idxgioutput6-getdesc1),
[EnumProcesses](https://learn.microsoft.com/en-us/windows/win32/api/psapi/nf-psapi-enumprocesses),
[QueryFullProcessImageNameW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew),
and [OcrEngine](https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrengine?view=winrt-26100).

## Global hotkey broker and Authenticode

Segra registers configurable hotkeys with OBS/libobs for normal use, then runs a separate broker
for the elevated-game case. That broker polls physical key state and validates the client's signer
before accepting its named-pipe connection. A simple `RegisterHotKey` listener is not an equivalent
substitute for that design.

The Rust side can use `windows` to bind `GetAsyncKeyState`, process/pipe APIs, and `WinVerifyTrust`
(plus certificate APIs used to compare signer identity). Keep the broker as a separate Windows
binary if isolation and restart/shutdown behavior are still required. Add its `uiAccess="true"`
manifest and keep the existing privileged-client checks.

**Release constraint:** Microsoft documents that a UIAccess application must be Authenticode
signed and installed in a secure location (the current manifest specifically expects Program
Files). Segra's CI signing step therefore has to sign both the rewritten main executable and the
broker, and the installed copies must pass the same signer check. An unsigned local build cannot
exercise the privileged hotkey path; keep a testable unprivileged fallback using OBS hotkeys.

Preserve `GetAsyncKeyState` semantics: the high bit indicates the key is currently down; the low
"pressed since last call" bit can be consumed by another process and is not a reliable event
queue. Preserve modifier/main-key edge tracking and avoid blocking or doing UI work inside the
poller.

Primary sources: [UIAccess security requirements](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-securityoverview),
[GetAsyncKeyState](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getasynckeystate),
[RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey),
and [WinVerifyTrust](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust).

## Suggested target dependency/features

```toml
[target.'cfg(windows)'.dependencies]
windows = { version = "0.62.2", features = [
  # Select only the generated modules actually used by each crate.
  "Win32_Foundation",
  "Win32_Devices_Display",
  "Win32_Graphics_Direct3D11",
  "Win32_Graphics_Dxgi",
  "Win32_Graphics_Dxgi_Common",
  "Win32_Graphics_Gdi",
  "Win32_Media_Audio",
  "Win32_Security_WinTrust",
  "Win32_System_Com",
  "Win32_System_ProcessStatus",
  "Win32_System_Power",
  "Win32_System_Threading",
  "Win32_System_Wmi",
  "Win32_UI_HiDpi",
  "Win32_UI_Input_KeyboardAndMouse",
  "Win32_UI_WindowsAndMessaging",
  "Foundation",
  "Globalization",
  "Graphics_Imaging",
  "Management_Deployment",
  "Media_Ocr",
  "Storage_Streams",
] }
wasapi = "0.28"
```

This is a feature inventory, not a final manifest: the port may need additional generated modules
for security certificates, Shell/COM dialogs, registry access, and other APIs. `wasapi` 0.28.0
depends on `windows` 0.62.2, so aligning the direct dependency avoids exposing two versions of the
projected COM types. Keep Windows dependencies target-specific. Prefer a single module per OS
service and pure Rust data types at the shared boundary.

## Open research/decision items

- A specific native GUI framework must be chosen separately; it will own tray icon, dialogs,
  clipboard, and UI-thread dispatch. It should not be selected from this Windows API review.
- OBS/libobs integration, recorder behavior, packaging/updating, and video/audio transform libraries
  need their own research; this note does not choose or replace them.
- Windows-first does not settle the later Linux behavior for global hotkeys, display metadata,
  HEVC installation, or hardware audio IDs. Keep those differences behind the platform boundary.
- The current cloud environment is Linux. .NET SDK 10 is installed and the `win-x64` target has
  been cross-built here, but the Windows application cannot execute on this host. Privileged
  hotkeys, physical device events, OCR-language behavior, and HDR still need characterization on
  a provisioned Windows runner, with hardware-specific jobs called out separately.
