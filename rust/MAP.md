# Segra native Rust migration map

## Goal

Replace Segra's C# desktop backend and React/WebView UI with a native Rust desktop application. Preserve all current Windows features first while retaining Linux support, and preserve existing settings, media/content formats, and local message protocols. Keep the original source as reference until the user approves cutover.

## Decisions

See DECISIONS.md. User-selected architecture: eframe/egui UI, libmpv playback prototype, libobs capture engine, and Rust Anything unit gates plus a desktop UI gate.

The user answered the OBS version question with “segra compatibility list”; this map interprets that as retaining Segra's current OBS 32.2.2 runtime and validating bindings against it. Add the current runtime and codec/plugin combinations to the compatibility matrix before changing any version.

## Current measured state

- C# analyzer: 131 source files, 35,948 LOC, 51 units, no original test files, three parser errors; 27 units ready and 24 caution.
- TypeScript analyzer: 21 source files, 19,374 LOC, 92 UI files, 14 units, no test files; the analyzer labels 10 UI units as keep, overridden by the user's decision to replace the React UI.
- Rust Anything still lists 189 backend and 56 frontend obligations for the whole app; app-wide behavior remains open. Ported unit recordings cover `clampInt` (243), Models predicates (1,400), Authenticode (356), HotkeyProtocol (30), and hotkey poller state (231).
- The original Windows target cross-built on this Linux host with .NET SDK 10.0.404 using RuntimeIdentifier=win-x64. The native Windows UI, OBS, playback, privileged hotkeys, devices, OCR, and HDR cannot run on this host.
- The original C# and TypeScript applications remain the active release path. The new `rust/app` crate is a native eframe shell; the hotkey broker calls Rust for poller state. `rust/number-utils-rs`, `rust/models-rs`, `rust/hotkey-protocol-rs`, `rust/authenticode-rs`, and `rust/hotkey-poller-rs` are Rust ports/scaffolds. `rust/PORT_MAP.md` is the C# root map (3/51 units); `rust/frontend-map.json` snapshots the separate TypeScript map (2/14 units) from `rust-anything map Frontend --crates rust --json`.
- `rust/app/src/obs_runtime.rs` owns pinned OBS 32.2.2 startup, module loading, and shutdown on one worker thread. Windows now has manual session capture and a `replay_buffer` output, both using the primary display, default desktop audio when available, x264/AAC, and Segra metadata. The replay path reads the configured buffer duration/size, saves through OBS's replay-save signal, reads MP4 duration, and honors clear-after-save. Device selection and per-device audio routing, game/window capture, hardware encoder choice, HDR, multi-track recording, and a real display-device run remain open.
- The native Settings page edits and persists the recording mode, replay-buffer duration/size, always-on buffer, and clear-after-save preferences while retaining unknown settings. Manual session capture reads resolution, frame rate, rate control, and bitrate. Buffer mode starts and saves manually; always-on startup and Hybrid's simultaneous session and buffer outputs are still open.

## Gate

- Run rust-anything record/build/diff/bench/gate for each bridgeable source unit. Keep the Rust Anything gate as the definition of done for each unit.
- `rust/gate.sh` checks that the committed HotkeyProtocol reference vectors still match the original C# implementation, runs every discovered unit gate and the C# smoke through the Rust hotkey FFI, then runs native app formatting, Clippy, and tests. The app tests use egui_kittest for navigation and settings interaction.
- Add Rust tests for native state, file-format, protocol, and player behavior.
- Use egui_kittest for headless page and interaction tests, plus a Windows integration gate for window rendering, files/dialogs, signed hotkey broker, libobs, libmpv, audio devices, and representative media.
- Rust Anything's app replay/front-door supports CLI and server behavior and does not exercise a desktop UI. Use the agreed unit and UI gates for the native desktop path; do not scaffold a server front door for Segra.
- The application gate must include cargo fmt, clippy with warnings denied, cargo test, every unit gate, and the Windows UI/media smoke job. A unit only moves to done when its gate passes.

## Order

1. Done: bootstrap the migration workspace, unit-gate runner, and first verified unit gate.
2. Done: bridge portable helpers/predicates, gate the message protocol, Authenticode boundary, and hotkey state, and integrate the Rust hotkey poller into the broker. Windows DLL packaging and smoke pass in GitHub Actions run `48014541814`.
3. In progress: build the native eframe shell and compatibility-safe Rust settings layer; flesh out the six pages and native models. The first shell has navigation, replay/library/editor surfaces, and JSON5 settings round-tripping for selected booleans.
4. Port the backend service graph and game integrations in dependency order; the C# analyzer finds a 33,109 LOC import knot that needs a coordinated Rust core rather than thin wrappers between mutually dependent units.
5. Build the Windows platform layer using the researched windows/WASAPI APIs; retain the separate signed UIAccess hotkey broker behavior.
6. Prototype libmpv inside eframe and verify simultaneous track mixing, per-track controls, seeking/rate behavior, and renderer interop before integrating the editor.
7. Port all six pages and the video editor interactions to eframe/egui, using the existing settings, content, and local protocol compatibility requirements.
8. In progress: retain libobs at OBS 32.2.2 and the current FFmpeg command/binary contract. Native startup, idle video/audio, Windows manual sessions, and manual Buffer mode are wired. Gate recording and replay saves on a physical display, then continue with always-on/Hybrid modes, HDR, multi-track recording, clipping, thumbnails, and updates.
9. Build the Windows Velopack package and signing path. Revisit Linux implementation and packaging after the Windows checkpoint.

## First unit checkpoint

`Frontend/src/Utils/NumberUtils.ts#clampInt` was approved with end state `scaffold` and passed its Rust Anything gate. The implementation is in `rust/number-utils-rs`; the N-API binding is temporary and is not enabled in the original UI. The source function stays in TypeScript until the native UI uses the Rust logic directly.

| Check | Result |
| --- | --- |
| Recorded cases | 243/243 exact; 7/7 original lines covered |
| Held-out cases | 50 fresh + 50 perturbed matched (seed 597532806 on the latest gate run) |
| Unit tests | 4 tests, 24 assertions |
| Rust Anything gate | passed; fmt, Clippy, tests, build, behavior, held-out, and size all green |
| Diff | 243/243, no mismatches |
| Bench | TypeScript 50.2 ns vs N-API Rust 266.6 ns (~0.19x); wrapper is slower, so it remains a migration scaffold |
| Native app gate | pending the `rust/app` crate and Windows UI/media runner |

Do not enable this helper through N-API in the existing React app; the native Rust UI will call the port in process.

## Second unit checkpoint

`Frontend/src/Models/` was approved with end state `scaffold`. The Rust Anything bridge exposes seven WebSocket message predicates. `includeInHighlight` and `menuItemHasContent` remain TypeScript because the bridge cannot lower their `BookmarkType` and `Content` parameters. Type-only declarations, `initialState`, and `initialSettings` are not part of the function gate and still need Rust representations in the native model layer before cutover.

| Check | Result |
| --- | --- |
| Recorded cases | 1,400/1,400 across seven predicates; all 58 executable source lines covered |
| Error parity | Seven null-message TypeErrors match exact messages (`--messages`) |
| Held-out cases | 189 fresh inputs matched (seed 646899228); 37 candidates outside declared parameter types were skipped by the tool |
| Unit tests | 4 port tests, 21 assertions (the generated JavaScript support module has two additional tests) |
| Rust Anything gate | passed; formatting, Clippy, tests, build, size, API, behavior, and held-out checks green |
| Diff | 1,400/1,400 exact; zero unchecked messages, mismatches, or dropped cases |
| Bench | TypeScript 34.7–36.2 ns vs N-API Rust 719.8–781.9 ns per call; bridge overhead dominates these tiny predicates |
| Native app gate | pending the `rust/app` crate and Windows UI/media runner |

This checkpoint covers the seven bridgeable predicates; the two JS-only helpers and native Rust data models remain open before application cutover.

## Third unit checkpoint

`HotkeyBroker/Segra.Hotkeys/HotkeyProtocol.cs` was approved with end state `scaffold`. Rust Anything bridges `PipeNameForSession`; it leaves five methods in the original because its C# bridge cannot lower `BinaryReader`/`BinaryWriter`. The Rust crate also implements the byte protocol directly, with a C# reference executable emitting compatibility vectors. `rust/gate.sh` reruns that executable and compares its exact JSON output to the checked-in vectors before running unit gates, so a changed original protocol fails the gate until the vectors and Rust tests are reviewed together.

| Check | Result |
| --- | --- |
| Rust Anything recording | 30 valid cases for `PipeNameForSession`; 35 generated, 0 dropped |
| Diff | 30/30 exact; no mismatches |
| Held-out cases | skipped by Rust Anything for C# JSON-dispatcher bridges; recorded inputs are the only bridge inputs checked |
| Protocol compatibility tests | 4 Rust tests, 18 assertions against C# reference output: constants, session pipe name, little-endian frames, key-count clamp, unknown message bytes, binding limit, and .NET error types/messages |
| Reference freshness | C# harness output matches `reference/reference-results.json`; checked automatically by `rust/gate.sh` |
| Rust Anything gate | passed; formatting, Clippy, tests, build, size, and all 30 recorded behaviors green |
| Bench | .NET 196.9 ns vs JSON/P/Invoke Rust 2,434.4 ns per call (~0.08x); bridge overhead dominates and is not representative of direct Rust use |
| Native app gate | pending; the Rust codec is not yet wired into the signed Windows broker or desktop app |

The five binary methods remain listed as bridge-kept in the generated C# port map. Their Rust implementations are covered by supplemental C# reference-vector tests, but the source stays unchanged until the native broker integration is implemented.

## Fourth unit checkpoint

`HotkeyBroker/Segra.Hotkeys/Authenticode.cs` was approved with end state `scaffold`. The Rust port implements signer thumbprint extraction through CryptoAPI, WinVerifyTrust with the same UI, revocation, state, and cache flags as the C# source, and the `IsSignedLike` composition.

| Check | Result |
| --- | --- |
| Rust Anything recording | 356 generated cases across three exports; 0 dropped |
| Diff | 356/356 exact; error messages disabled, so 111 `System.DllNotFoundException` cases were checked by type only |
| Error context | The recorded `HasValidSignature` failures come from the Linux host lacking `wintrust.dll`; they do not exercise Windows signature verification |
| Held-out cases | skipped by Rust Anything for C# JSON-dispatcher bridges |
| Unit tests | 3 Rust tests pass for missing reference/signer files and the non-Windows API boundary |
| Rust Anything gate | passed; formatting, Clippy, tests, unsafe annotations, build, size, API, and recorded behavior green |
| Windows compile | `cargo check` and Clippy pass for `x86_64-pc-windows-gnu` |
| Bench | Linux-only comparison: C# throws for missing `wintrust.dll` (~218.6 µs) and Rust returns the same exception class (~13.4 µs); this is not a Windows performance result |
| Windows runtime gate | pending signed and unsigned file checks on a Windows runner |

Keep this unit marked partial until a Windows run verifies an unsigned file and signed files with matching and different signer certificates. The Linux Rust Anything gate does not exercise the cryptographic behavior because every generated path is synthetic and the WinTrust P/Invoke fails on this host.

## Fifth unit checkpoint

The user asked to complete the port, authorizing continuation through the remaining migration checkpoints. Rust Anything cannot bridge the internal stateful `HotkeyPoller` class directly, so its C# behavior reference remains in `HotkeyPollerState.cs`. Production `HotkeyPoller.cs` samples physical key state through Win32 and delegates binding seeding, rising-edge tracking, and overlap priority to Rust through the `HotkeyPollerNative.cs` SafeHandle/FFI adapter. The broker project builds the Windows MSVC Rust DLL and copies it beside build and publish outputs.

| Check | Result |
| --- | --- |
| Rust Anything recording | 231 cases; 0 threw |
| Diff | 231/231 exact |
| Rust tests | 6 Cargo tests pass, including a C ABI lifecycle/edge test; Rust Anything reports 5 port tests and 7 assertions |
| Rust Anything gate | passed; formatting, Clippy, tests, build, size, API, behavior, and recorded cases green |
| Behavior covered | binding seeding while keys are held, rising edges, one fire per press, most-specific overlap, unrelated held keys, empty bindings, ties, malformed traces |
| Rust C ABI integration | C# smoke test passed on Linux using the Rust `cdylib`; injected key-state coverage includes overlap, repeated holds, release/repress, and binding-time seeding |
| Broker compile | Windows-target .NET source build succeeded with 0 warnings and 0 errors (`PublishAot=false`); `cargo check --target x86_64-pc-windows-gnu` passed |
| Full local gate | `rust/gate.sh` passed all five Rust Anything crates and the Rust-backed C# smoke; native app/UI checks remain pending because `rust/app/Cargo.toml` does not exist |
| Windows native DLL | MSVC link/load smoke passed in GitHub Actions run `48014541814`; this Linux host lacks `x86_64-w64-mingw32-gcc` |
| Held-out inputs | skipped for this C# JSON-dispatcher bridge; the 231 recorded traces are checked |

Keep this checkpoint partial until real Windows Authenticode fixtures verify unsigned files and signed files with matching and different signer certificates. The broker MSVC DLL smoke passes; native app and UIAccess packaging are still future gates.

## Sixth milestone — native UI shell

The user selected eframe/egui and directed us to complete the native port. `rust/app` now contains the native shell for the replay buffer, clips, highlights, sessions, video editor, and settings pages. It preserves unknown settings keys and the C# loader's JSON comments/trailing-comma tolerance while updating selected existing booleans with an atomic write and `.bak` recovery copy. A `cfg(windows)` system power callback delivers suspend and automatic-resume events to the Rust app loop. The read-only media scan fills the library pages, and the editor has a runtime-loaded libmpv audio-only playback prototype with native transport, media track discovery, and per-track mixing controls. OBS capture actions, metadata mutations, video rendering, packaged libmpv runtimes, and the remaining Windows services are still disconnected.

| Check | Result |
| --- | --- |
| Linux build | `cargo build --release` passed; native binary built at `rust/app/target/release/segra-native` |
| App tests | 10 passed, including media loading, an egui clip listing, power-event mapping, settings interaction, and path normalization |
| Local lint | `cargo fmt --check` and Clippy with warnings denied passed for Linux and `x86_64-pc-windows-msvc` |
| Windows target | `cargo check --target x86_64-pc-windows-msvc` passed on this host, including the native power callback binding |
| Full local gate | `rust/gate.sh` passed all six Rust Anything gates, the broker FFI smoke, and 10 native app tests |
| Previous GitHub builds | runs `48017323976`, `48019351769`, and `48022840432` passed; the latest uploaded `segra-native-linux-x64` and `segra-native-windows-x64` artifacts |
| Windows UI/media runtime | still pending; target check does not launch a window or test capture/playback |

The native app gate is `cargo fmt`, Clippy with warnings denied, Cargo tests, and egui_kittest navigation/settings interaction tests. GitHub Actions now builds release Linux and Windows x64 app binaries and uploads each as a workflow artifact; the Windows job also retains the broker DLL smoke. Do not call this feature-complete or switch the installer until the capture, media, platform, packaging, and Windows integration gates are ported.

Rust Anything's analyzer reports no public exports for the C# callback-only `Backend/Windows/Power/` unit, so the bridge command cannot scaffold it. Its native equivalent is implemented directly in `rust/app/src/platform/power.rs` and covered by event-mapping tests plus an MSVC target check. It remains partial until a Windows runtime receives suspend and automatic-resume notifications and the Rust OBS service applies the corresponding pause/resume behavior.

## Seventh unit checkpoint — path normalization

`rust/path-utils-rs` ports the `Normalize` and `NormalizeOrNull` helpers. Rust Anything recorded 422 cases from the canonical C# file and reports 422/422 exact; the crate gate passed all checks. The C# overloads of `Combine` remain outside this bridge because Rust Anything cannot distinguish overloaded names. The native settings loader now uses the Rust helper to normalize `contentFolder` and `cacheFolder`, and a UI/app test covers legacy Windows separators. `rust/gate.sh` runs this as its sixth unit gate.

The C# app project's conditional Windows services exceed Rust Anything's generated driver, so the crate uses a minimal recording project under `rust/path-utils-rs/original/` and a symlink to the canonical C# source. This keeps the recorded fingerprint tied to the real source while isolating unit compilation. The analyzer aggregates this helper into `Backend/Shared/`, so `rust/PORT_MAP.md` does not yet list the separate file crate; the whole `Backend/Shared/` unit remains open.

## Eighth checkpoint — read-only media library

`rust/app/src/media_library.rs` now reads `metadata/{Full Sessions,Replay Buffers,Clips,Highlights}` from Segra's configured cache folder on a background thread. It accepts the PascalCase JSON written by the C# service and camelCase names used in frontend payloads, normalizes stored paths, hides dotfiles, omits malformed or stale entries, and sorts by creation time as the C# loader does. The native Clips, Highlights, and Sessions pages list matching items; the replay page shows saved replay-buffer activity. This milestone does not write metadata or implement search, editing, playback, thumbnails, or delete/rename operations.

The service regression checks valid, hidden, malformed, stale, and Windows-style path cases. The egui_kittest check verifies a saved clip is visible by title and game. App tests are now 10/10; local Clippy with warnings denied and formatting also pass after this feature was added.

## Unit inventory

Backend units from rust-anything analyze --whole-app:

| Unit | Analyzer wave | State |
| --- | ---: | --- |
| Backend/Api/ | 1 | open |
| Backend/App/ | 1 | open |
| Backend/Auth/ | 1 | open |
| Backend/Core/ | 1 | open |
| Backend/Core/Models/ | 1 | open |
| Backend/Games/ | 1 | open |
| Backend/Games/Battlefield6/ | 1 | open |
| Backend/Games/CounterStrike2/ | 1 | open |
| Backend/Games/Deadlock/ | 1 | open |
| Backend/Games/Dota2/ | 1 | open |
| Backend/Games/Fortnite/ | 1 | open |
| Backend/Games/GrandTheftAuto/ | 1 | open |
| Backend/Games/LeagueOfLegends/ | 1 | open |
| Backend/Games/Minecraft/ | 1 | open |
| Backend/Games/ModernWarfare4/ | 1 | open |
| Backend/Games/Overwatch/ | 1 | open |
| Backend/Games/Pubg/ | 1 | open |
| Backend/Games/RainbowSixSiege/ | 1 | open |
| Backend/Games/RocketLeague/ | 1 | open |
| Backend/Games/RunescapeDragonwilds/ | 1 | open |
| Backend/Games/Rust/ | 1 | open |
| Backend/Games/SteamTimeline/ | 1 | open |
| Backend/Games/TheFinals/ | 1 | open |
| Backend/Games/Valorant/ | 1 | open |
| Backend/Games/WarThunder/ | 1 | open |
| Backend/Games/Wardogs/ | 1 | open |
| Backend/Media/ | 1 | open |
| Backend/Platform/ | 1 | open |
| Backend/Platform/Linux/ | 2 | open |
| Backend/Platform/Windows/ | 3 | open |
| Backend/Recorder/ | 1 | open |
| Backend/Shared/ | 1 | open |
| Backend/Windows/Audio/ | 2 | open |
| Backend/Windows/Codecs/ | 1 | open |
| Backend/Windows/Display/ | 1 | open |
| Backend/Windows/Input/ | 1 | open |
| Backend/Windows/Input/HotkeyBroker/ | 1 | open |
| Backend/Windows/Power/ | 1 | partial: Rust callback compiles for MSVC and maps suspend/resume events; Windows runtime notification and OBS pause/resume actions pending |
| Backend/Windows/Storage/ | 1 | open |
| Backend/Windows/Watchers/ | 0 | open |
| Backend/Windows/WebView2/ | 0 | open |
| HotkeyBroker/Segra.Hotkeys/Authenticode.cs | 0 | partial: Rust Anything gate and Windows-target compile pass; real Authenticode runtime vectors pending |
| HotkeyBroker/Segra.Hotkeys/BrokerLog.cs | 0 | open |
| HotkeyBroker/Segra.Hotkeys/BrokerServer.cs | 0 | open |
| HotkeyBroker/Segra.Hotkeys/HotkeyPoller.cs | 0 | partial: physical polling delegates to Rust FFI; Windows runtime smoke pending |
| HotkeyBroker/Segra.Hotkeys/HotkeyPollerNative.cs | 0 | partial: SafeHandle/PInvoke adapter; Linux integration smoke passes, Windows DLL packaging smoke pending |
| HotkeyBroker/Segra.Hotkeys/HotkeyPollerState.cs | 0 | partial: C# Rust Anything reference gate passed 231/231; Rust C ABI is integrated into production broker |
| HotkeyBroker/Segra.Hotkeys/HotkeyProtocol.cs | 0 | partial: pipe-name bridge gated; Rust binary codec matches C# reference vectors; broker integration pending |
| HotkeyBroker/Segra.Hotkeys/NativeMethods.cs | 0 | open |
| HotkeyBroker/Segra.Hotkeys/Program.cs | 0 | open |
| Properties/ | 0 | open |

Frontend units from a separate TypeScript analysis. The analyzer's keep state is replaced by the user's accepted native-UI scope:

| Unit | Analyzer wave | State |
| --- | ---: | --- |
| public/ | 0 | open |
| src/App.tsx | 1 | open |
| src/Components/ | 1 | open |
| src/Components/Settings/ | 1 | open |
| src/Components/icons/ | 0 | open |
| src/Context/ | 1 | open |
| src/Hooks/ | 1 | open |
| src/Models/ | 1 | partial: 7 predicates gated; 2 JS-only helpers and native model data pending |
| src/Pages/ | 1 | open |
| src/Services/ | 0 | open |
| src/Utils/ | 1 | open |
| src/lib/ | 0 | open |
| src/main.tsx | 2 | open |
| src/menu.tsx | 1 | open |

## Research

- research/native-ui.md — eframe/egui, libmpv/GStreamer/FFmpeg playback, and UI gate.
- research/obs-media.md — OBS/libobs, FFmpeg processing, and Zstandard.
- research/windows-platform.md — Windows bindings, WASAPI, display, OCR, hotkeys, signing.
- research/packaging.md — Velopack, release channels, version parsing, logs, and Windows packaging.

## Open risks

- `libobs-wrapper` is not used because its published crate targets OBS 32.1. The current runtime code uses a narrow dynamic FFI surface and exact 32.2.2 `obs_video_info`/`obs_audio_info` layouts checked against the OBS headers. CI smoke checks symbol availability and startup, but neither manual sessions nor replay-buffer saves can be exercised without a physical Windows display and audio device.
- The OBS runtime now has manual MP4 sessions and a manual replay-buffer path, but capture parity remains incomplete: always-on/Hybrid modes, game/window capture, selected audio devices, hardware encoder selection, HDR, separate audio tracks, hotkeys, clips, and recovery remain open. The packaged Windows artifact is an integration build, not a finished recorder.
- libmpv is approved and has an audio-only eframe editor prototype with a Linux runtime smoke test in CI. Representative media, live multi-track mixing, embedded video rendering, and redistributable runtime packaging remain gates; any switch to GStreamer returns to the user.
- A Windows runner is required for the native app and hardware-specific gates. This Linux host can cross-build the original Windows target but cannot execute it.
- No original tests or recorded cases exist. Unit behavior must be recorded before each port; application obligations remain open until a case exercises them or the user makes a recorded decision.
- Windows release packaging uses Velopack/vpk and SignPath; preserve the package identity, feeds, and signed UIAccess broker.

## Checkpoint policy

Use the default checkpoint after each migration wave. At each checkpoint, update this map and HANDOFF.md with completed units, gate/replay results, blockers, and the next claim. The user has directed us to complete the full port, so continue through the remaining units under that authorization. Keep the original as the behavior reference until the native app gates pass and cutover is reviewed.
