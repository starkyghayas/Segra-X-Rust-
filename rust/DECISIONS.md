# Migration decisions

Each accepted item records a user choice or a default that follows the explicit scope. New decisions supersede old ones; do not rewrite history.

## ADR-001: Native desktop application
Status: accepted (2026-12-08)
Context: Segra is a desktop recorder with a React/WebView UI and C# backend. The analyzer misclassifies it as a server because it sees embedded local servers.
Decision: Replace the UI and backend with a standalone native Rust desktop application. Do not scaffold a server front door.
Consequences: The app gate needs desktop interaction tests in addition to per-unit Rust Anything gates.

## ADR-002: Windows-first scope
Status: accepted (2026-12-08)
Context: The current project targets Windows and Linux, and Windows contains the broadest capture, audio, display, and hotkey surface.
Decision: Preserve every current Windows feature in the first milestone. Continue Linux support in a later milestone.
Consequences: Keep shared service/data boundaries portable; Windows-only behavior stays behind cfg(windows) modules.

## ADR-003: Replace React/WebView with eframe/egui
Status: accepted (2026-12-08)
Context: The user chose a Rust UI. Research identified eframe/egui as the closest fit for custom timeline drawing and Windows/Linux support.
Decision: Use eframe/egui for the native UI, including the settings, sessions, clips, highlights, replay buffer, and video editor pages.
Consequences: Recreate current layout/interaction semantics and accessibility. Browser video/audio behavior needs a separate player subsystem.

## ADR-004: Preserve existing contracts
Status: accepted (2026-12-08)
Context: The user asked to preserve settings, media formats, and local message protocols.
Decision: Keep existing settings/config data, media/content formats, local IPC/message protocols, and path conventions compatible during the port.
Consequences: Record contract cases before changing each unit. A format/protocol change needs a later, separate user decision.

## ADR-005: Keep libobs capture engine
Status: accepted (2026-12-08)
Context: The user approved retaining libobs to preserve game/display capture, replay buffer, HDR, and multi-track recording.
Decision: Keep the bundled OBS/libobs engine and move Segra's application/UI code to Rust.
Consequences: Current OBS runtime is 32.2.2. The response “segra compatibility list” is interpreted as retaining this version and documenting a compatibility matrix. Validate wrapper compatibility before selecting it; keep missing calls in a small reviewed FFI layer.

## ADR-006: Prototype libmpv playback
Status: accepted for prototype (2026-12-08)
Context: The user selected libmpv for the native editor playback prototype.
Decision: Prototype libmpv in eframe and gate multi-track audio controls, seeking, playback rate, codec handling, and renderer interop.
Consequences: Do not make it the shipping player until the Windows playback gate passes. If it fails, present the GStreamer fallback decision to the user.

## ADR-007: Windows API and audio layer
Status: proposed
Context: Research found that Segra depends on Core Audio roles, endpoint IDs/notifications, WinRT OCR, display/HDR, process discovery, power events, UIAccess hotkeys, and signing.
Decision: Use Microsoft's windows bindings with WASAPI for Windows-specific API calls and audio-device behavior.
Consequences: Keep Windows handles/COM types behind narrow platform modules. Hardware and privileged behavior need a provisioned Windows gate.

## ADR-008: Media processing and replay compression
Status: proposed
Context: Segra already ships FFmpeg for media transforms and uses Zstandard only in Rainbow Six replay parsing.
Decision: Keep FFmpeg as a bundled subprocess for cuts, muxing, thumbnails, waveform generation, and compression; use a Rust Zstandard decoder for replay frames.
Consequences: Preserve arguments, progress/error behavior, stream mapping, metadata, cancellation, and output cleanup. Record actual media fixtures.

## ADR-009: Update and release path
Status: proposed
Context: Segra currently uses Velopack stable/beta feeds, package identity, installer/update semantics, and SignPath signing.
Decision: Use Velopack's Rust integration and preserve vpk package/feed/signing behavior.
Consequences: The release build still needs vpk tooling; validate update/restart and stable/beta transitions on Windows.

## ADR-010: Logging contract
Status: proposed
Context: Segra writes a support log at the current AppData location, redacts user paths, and trims 10 MiB to about 8 MiB on a line boundary.
Decision: Use tracing with a custom writer to keep the path, formatting, redaction, and trim behavior.
Consequences: Compare rendered output and trimming against recorded examples.

## ADR-011: Unit and desktop gates
Status: accepted (2026-12-08)
Context: Rust Anything gate validates a bridged logic unit; app replay/front-door only exercise CLI/server behavior.
Decision: Use rust-anything gate for each migrated logic unit, egui_kittest for headless UI interactions, and a Windows integration smoke gate for the actual app/media/platform path.
Consequences: Do not claim a desktop port complete while any unit gate or the Windows UI/media gate is open.

## ADR-012: Checkpoints and cutover
Status: accepted (2026-12-08)
Context: The user asked for a full native port, and the original is the reference needed to verify compatibility.
Decision: Pause after each migration wave for a checkpoint; keep original source as reference until the user approves cutover.
Consequences: Update MAP.md and HANDOFF.md at each checkpoint. Do not remove the original or change production release feeds as part of this port.
