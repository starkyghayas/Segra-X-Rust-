# OBS and media stack: Rust migration research

Status: Windows-first native Rust port research; the OBS runtime bootstrap targets the pinned OBS 32.2.2 bundle.

## What Segra currently depends on

- `Backend/Recorder/OBSService.cs` owns an in-process libobs runtime through `ObsKit.NET`. It configures scenes/canvases, game/window/display capture, multiple audio inputs and tracks, encoders, recording and replay outputs, HDR/color-space behavior, source hook signals, previews, and coordination with a separately running OBS Studio instance.
- `Backend/Recorder/OBSService.Webcam.cs` adds a separate webcam scene/output and matches its replay save to the main recording.
- `Backend/Media/FFmpegService.cs`, `ClipService.cs`, `HighlightService.cs`, and `CompressionService.cs` launch FFmpeg as a subprocess for probing, thumbnails, waveform generation, clipping, concatenation, compression, and output muxing. The app parses FFmpeg progress/errors and relies on exact stream maps, audio track titles, MP4 fast-start, copy-vs-reencode, and hardware/software encoder choices.
- `Backend/Games/RainbowSixSiege/ReplayReader.cs` is the only source that uses `ZstdSharp`: it scans replay bytes for Zstd frame magic, skips invalid frames, finds each frame boundary, sums known frame sizes, decompresses the valid frames, then parses the joined payload. `ZstdSharp.Port` is declared in `Segra.csproj`; it is not the app's video-compression implementation.
- Segra’s Linux package currently pins OBS 32.2.2 (`build-flatpak.sh`). The Windows-first port needs one explicit OBS version for the Rust runtime and bindings.

## OBS capture/runtime

### Candidate: `libobs-rs`

The Rust project offers three layers: `libobs-simple` for standard record/stream/replay workflows, `libobs-wrapper` for scenes, sources, dynamic plugin settings, encoders, outputs, signals and displays, and generated `libobs` bindings for uncovered API calls. Its README says Windows and Linux are the primary runtime-tested platforms and documents source-built Linux CI coverage for recording, replay, scenes, audio, media, hotkeys/property actions and X11 preview.

For Segra, `libobs-wrapper` is the closer starting point than `libobs-simple`: the recorder selects specific plugins and encoders at runtime and controls capture sources, multi-track routing, HDR, replay-save lifecycle, and source signals. The wrapper README also describes dynamic capability discovery and raw `sys` access when a safe wrapper is missing.

Constraints to resolve before adoption:

- The crate API is explicitly described by its maintainers as unstable and still incomplete (README reports 55% coverage). Segra uses custom behavior such as game-capture hook ownership/fallback, NVENC capability probing, private canvas screenshots, and special OBS Studio contention handling; verify each required call against the wrapper before committing to it. Missing stable calls may require a small reviewed wrapper extension or isolated FFI layer.
- Crates.io currently lists `libobs-wrapper` `10.0.2+32.1.0`; Segra’s Linux packaging pins OBS 32.2.2. Pin and test a matching OBS release, or prove ABI/plugin compatibility for the chosen version pair. Do not silently mix wrapper headers and runtime/plugin versions.
- `cargo-obs-build` says it downloads prebuilt OBS binaries for Windows and builds OBS from source on Linux. Its source-install path and plugin/data layout must fit Segra’s existing packaging. Windows-first can use its Windows path; Linux support will require a separate source/build checkpoint.
- Keep OBS’s native runtime and plugin bundle as an explicit dependency. “Rust-native app” can replace C# code without reimplementing OBS’s capture/encoder engine. If the requirement means no native C/C++ runtime at all, parity with Segra’s current OBS capture design needs a separate redesign.

`obws` / OBS WebSocket is a possible remote-control client, not a drop-in replacement for this in-process design. It would require an OBS Studio process and does not by itself preserve Segra’s private libobs instance, source/canvas callbacks, capture lifecycle, or direct encoder/output graph.

**Current implementation:** `rust/app/src/obs_runtime.rs` loads only the pinned OBS 32.2.2 ABI (upstream reports `32.2.2`; Segra's bundle reports `32.2.2-segra`), starts libobs and its modules on one worker, and shuts it down on that worker. It uses a small dynamic FFI boundary instead of compiling against the 32.1 wrapper headers. The native app matches the C# idle baseline: 64×36 at 2 FPS, NV12, bilinear scaling, default SDR range/colorspace, and 44.1 kHz stereo. It initializes COM in MTA mode on Windows and sets video/audio before loading modules, matching ObsKit's standard order. Unit checks validate the struct layout and configuration values against the exact headers and wrapper source; Windows CI smoke-tests bootstrap only because its runner has no capture-device/display integration gate yet. Sources, recording outputs, replay saves, and capture are not implemented.

**Next recommendation:** add one verified scene and capture-source path, then gate source lifecycle on a Windows machine with a display device before building recording/replay outputs. Keep the runtime bundle and plugin list explicit. Do not select the WebSocket path as the default integration.

## FFmpeg and media files

Segra already treats FFmpeg as a separately bundled executable and passes argument vectors without invoking a shell (`FFmpegService.RunSimple` uses `ProcessStartInfo.ArgumentList`). Keep that model for the first Rust port using `std::process::Command`; it avoids a new native FFmpeg linking/build matrix and preserves the current FFmpeg version, codec set, hardware acceleration, and command semantics. A small Rust helper may centralize process spawning/progress parsing, but must preserve stderr parsing, cancellation, output cleanup, MP4 metadata, and track-title behavior.

`ffmpeg-sidecar` provides a cross-platform iterator/builder around a standalone FFmpeg process and progress output; it is optional convenience, not required for parity. Its README notes that FFmpeg is the core engine and that downloading/including its binary carries a size/packaging choice. Reusing Segra’s pinned/bundled FFmpeg path is safer than letting a new helper download a different binary at runtime.

`ffmpeg-next` provides low-level bindings but its own README says it is in maintenance mode and that builds depend on FFmpeg headers/libraries and version selection. It is a poor first choice for code that currently shells out to FFmpeg and depends on a particular codec/plugin bundle. Consider it only for a media operation that must move in-process and after profiling/requirements justify the added link matrix.

Do not replace FFmpeg with a generic Rust media crate during the parity pass. Clip joining/cutting, metadata preservation, SDR/HDR thumbnail filters, software and hardware encoders, progress/error reporting, and audio stream mapping are user-visible behavior. Record representative files and compare produced files/metadata, not just successful process exit.

## Zstandard replay parsing

The `zstd` Rust crate is the established binding to `libzstd` and uses the interoperable Zstandard frame format (RFC 8878). It is a viable first port for `RainbowSixSiege/ReplayReader.cs` if native `libzstd` build/linking is acceptable. Preserve the current behavior of locating concatenated frames, rejecting malformed frames without aborting the whole scan, respecting unknown/error content-size markers, and parsing the concatenated decompressed bytes.

`ruzstd` is a Rust implementation described as a decoder; newer pure-Rust Zstandard encoders exist, but they need compatibility, malformed-frame, and performance validation before replacing the established codec. The replay parser only decompresses, so benchmark `ruzstd` against the actual replay corpus if avoiding C code is a hard requirement. The app’s settings/media behavior does not otherwise rely on `ZstdSharp`.

## Suggested gate coverage for these units

- OBS: startup/shutdown, runtime/plugin discovery, each capture-source creation/fallback, encoder capability selection, audio-track assignment, normal recording stop, replay-save success/failure/timeout, and webcam/main-output alignment.
- FFmpeg: safe path/argument handling, progress parsing, exit/error text, clip joins, multi-track metadata, thumbnail/HDR fallback, and output-file cleanup on failure/cancellation.
- Rainbow Six replay: real replay fixtures plus malformed/truncated frames, multiple frames, unknown content sizes, and the reader’s existing code-version/error paths.

The original app currently has no test files, and Rust Anything reports 188 uncovered obligations with no recorded app/unit cases. The native bootstrap smoke is a startup check, not a feature-parity gate. Full behavior still needs original-behavior recordings and fixtures.

## Primary sources

- OBS libobs API header: https://github.com/obsproject/obs-studio/blob/master/libobs/obs.h
- OBS Studio source and official releases: https://github.com/obsproject/obs-studio
- `libobs-rs` project README and support notes: https://github.com/libobs-rs/libobs-rs
- `libobs-wrapper` API overview: https://github.com/libobs-rs/libobs-rs/blob/main/libobs-wrapper/README.md
- `libobs-simple` API overview: https://github.com/libobs-rs/libobs-rs/blob/main/libobs-simple/README.md
- `cargo-obs-build` Windows/Linux installation behavior: https://github.com/libobs-rs/libobs-rs/blob/main/cargo-obs-build/README.md
- FFmpeg official CLI manual: https://ffmpeg.org/ffmpeg.html
- `ffmpeg-sidecar` implementation and packaging behavior: https://github.com/nathanbabcock/ffmpeg-sidecar
- `ffmpeg-next` maintenance/build notes: https://github.com/zmwangx/rust-ffmpeg
- `zstd` crate source: https://github.com/gyscos/zstd-rs
- Zstandard format specification, RFC 8878: https://www.rfc-editor.org/rfc/rfc8878.html
- `ruzstd` pure-Rust decoder source: https://github.com/KillingSpark/zstd-rs
