# Native Rust UI research

Status: the user selected eframe/egui for the all-Rust native UI, Windows first, with Linux planned after the Windows milestone.

## Segra UI requirements found in source

Segra currently has six main pages: replay buffer, clips, highlights, sessions, settings, and video editing. The settings page also contains many device, game, audio, hotkey, encoder, storage, account, and update controls. The video editor is the highest-risk UI surface: `Frontend/src/Pages/video.tsx` contains a zoomable timeline, draggable/resizable segments, markers, a canvas-rendered waveform, seeking, playback-rate controls, and keyboard shortcuts. Playback currently uses HTML video, while `Frontend/src/Hooks/useAudioTracks.ts` demuxes MP4 audio tracks and mixes/synchronizes them with Web Audio. Webcam overlays and animated preview cards also use HTML video elements.

The user has chosen to replace the React/WebView UI, target Windows first, and preserve settings, media formats, and local message protocols. Linux remains a later target from the existing project.

## Candidate toolkits

| Toolkit | Fit for Segra | Tradeoffs |
| --- | --- | --- |
| **egui + eframe** | Recommended for evaluation. Both the UI and application logic can be Rust. The official `eframe` application framework targets Windows and Linux as well as other platforms. `egui` exposes custom painting and texture APIs suited to a waveform and clip timeline with direct pointer interaction. | Immediate-mode state management is a substantial change from React components. Segra would need a separate media playback and multi-track audio subsystem; the GUI library is not a replacement for the current browser media stack. Custom keyboard, focus, accessibility, drag/resize, and high-DPI behavior need explicit coverage. |
| **Iced** | A strong alternative if a message-driven, component-oriented model is preferred. Its official project describes cross-platform Windows and Linux support; its canvas widget can host a custom timeline renderer. | The complex timeline and playback controls still require custom widgets and interaction logic. Media decoding and synchronized audio remain separate work. |
| **Slint** | A native desktop toolkit with Windows and Linux examples. A declarative UI can help separate layout from business logic. | The UI is authored in Slint's `.slint` language, not Rust. Confirm that this meets the user's meaning of a Rust-native UI before selecting it. Timeline drawing and media playback still need application-specific integration. |

Tauri is not included as a candidate: its normal desktop UI is a web frontend in a system WebView, which conflicts with the selected React/WebView replacement.

## Implementation direction

Use `eframe`/`egui` for the Windows milestone, while keeping backend services and UI state behind Rust modules that can later compile on Linux. It satisfies the explicit all-Rust UI direction, has first-party Windows/Linux support, and provides the low-level painting and texture building blocks for the custom editor. The libmpv renderer and multi-track audio spike remain separate gates.

Keep video/audio playback behind a separate player interface. Before selecting that dependency, research a Windows-capable decoder/output stack against Segra's required codecs, seek latency, multiple audio tracks, playback-rate behavior, webcam overlays, and later Linux support. Reusing the OS/browser's `<video>` implementation is not available after removing the WebView.

## Primary sources

- egui project README (pure-Rust immediate-mode GUI, native use, official eframe framework and platform targets): <https://github.com/emilk/egui>
- eframe API docs: <https://docs.rs/eframe/latest/eframe/>
- egui custom painting API: <https://docs.rs/egui/latest/egui/struct.Painter.html>
- egui texture API: <https://docs.rs/egui/latest/egui/struct.TextureHandle.html>
- Iced project README (cross-platform GUI and architecture): <https://github.com/iced-rs/iced>
- Iced canvas API: <https://docs.iced.rs/iced/widget/canvas/index.html>
- Slint project README (native toolkit, Rust business logic, `.slint` UI language, Windows/Linux examples): <https://github.com/slint-ui/slint>

## Video and multi-track audio playback

The existing editor is more than a single-track video preview. It seeks and changes playback speed while editing segments, shows webcam video over the main video, and lets users mute, solo, and adjust the volume of separate audio tracks. `useAudioTracks.ts` parses MP4 sample tables with mp4box, decodes tracks with WebCodecs, then schedules each track through its own Web Audio gain node. A replacement must preserve simultaneous track mixing, per-track gain/mute/solo, seeking and resync, playback rate, and alignment with video.

| Playback engine | Windows first | Multi-track behavior | Later Linux | Cost and risk |
| --- | --- | --- | --- | --- |
| **libmpv** | Full player engine with a libmpv embedding API. Its render API includes OpenGL and Direct3D 11 backends. mpv documents D3D11VA hardware decoding on Windows 8+ and provides `lavfi-complex` for selecting and mixing multiple tracks. | The normal audio-track option selects a single track. `lavfi-complex` can mix `[aid1] [aid2] amix [ao]`, but changing participating tracks requires replacing the graph. Live per-track gain and solo controls should be proven in a spike before adoption. | Same player API; mpv documents VA-API hardware decoding on Linux. | Best first prototype for playback controls and embedded video rendering. It is a native C library that must be bundled and called through FFI. Its D3D11/OpenGL render surface still has to interoperate with the chosen egui renderer. Codec support and hardware decoding depend on the packaged mpv/FFmpeg build, GPU, driver, and file profile. |
| **GStreamer** | `playbin3` provides playback, stream collections, stream selection, and A/V offset control. Official D3D11 decoder plug-ins exist for H.264, H.265, and AV1. A custom pipeline can connect audio branches to `audiomixer`, whose input pads have independent mute/volume controls. | Strong direct model for simultaneous track mixing and independent gain. `playbin3` defaults to no audio stream combiner, so it sends the selected stream directly; explicit stream selection and a combiner or custom pipeline are required. | GStreamer is available on Windows and Linux, with OS-specific runtimes and plug-in sets. | Good prototype if per-track controls outweigh integration work. Windows deployment must include the runtime and the plug-ins needed for the media Segra accepts. Mapping decoded frames into egui textures may require CPU copies; hardware surfaces and GPU sharing need measurement. |
| **FFmpeg libraries** | FFmpeg demux/decode APIs expose streams and seeking; hardware device APIs include D3D11VA and DXVA2. Its codecs are build-configured, so verify the shipped decoder list for H.264, HEVC, and AV1. | Can decode each audio stream and mix through libavfilter or application-owned mixing, but FFmpeg does not supply Segra's player clock, UI, or audio output. | The same APIs expose VA-API and other Linux hardware devices. | Most control over exact edit/playback behavior, and the most player code to write: synchronization, audio output, buffering, seek recovery, track controls, webcam composition, and renderer integration all belong to Segra. Hardware acceleration is build-, device-, and driver-dependent. |

### Recommendation for the playback prototype

Prototype **libmpv first** inside the planned egui window. It covers normal playback/seek/rate handling and documents both Windows D3D11 rendering and multi-track mixing in its filter graph, so one small spike can answer the two riskiest questions: whether Segra can set per-track gain/mute/solo while the graph is running, and whether the selected egui renderer can display mpv's GPU output without a frame copy. Include a short test file with H.264, HEVC, and AV1 video profiles that Segra actually ships, plus multiple AAC audio tracks; record which paths use hardware decode on the target GPU.

Keep **GStreamer** as the alternative if the mpv graph cannot support fast independent track controls. Its `audiomixer` explicitly provides synchronized mixing and per-input mute/volume, while `playbin3` exposes stream selection and A/V offset. Build a tiny `playbin3`/custom-pipeline prototype before choosing it, because the docs show that the default combiner behavior forwards one selected audio stream and Windows runtime plug-ins must be packaged deliberately.

Do not start with raw FFmpeg APIs unless the player needs frame/sample control that the two higher-level engines cannot reproduce. FFmpeg is a media toolkit rather than a ready-made application player; it leaves the clock, queueing, track mixer, and output-device behavior with the Segra port.

None of these playback engines is itself pure Rust. Using one still leaves Segra's UI, application logic, state, and integration code in Rust, but introduces a native C library/runtime and its distribution/license obligations. Confirm the GPLv2 distribution consequences and exact codec/plugin build for the selected engine before shipping it.

### Playback sources

- mpv playback options and hardware decode modes (`--aid`, D3D11VA, VA-API): <https://github.com/mpv-player/mpv/blob/master/DOCS/man/options.rst>
- mpv complex filter graphs and documented simultaneous audio-track mix: <https://github.com/mpv-player/mpv/blob/master/DOCS/man/options.rst#L8658-L8692>
- mpv seek and playback-control commands: <https://github.com/mpv-player/mpv/blob/master/DOCS/man/input.rst>
- mpv embedding client API: <https://github.com/mpv-player/mpv/blob/master/include/mpv/client.h>
- mpv render API (OpenGL, Direct3D 11, software backends): <https://github.com/mpv-player/mpv/blob/master/include/mpv/render.h>
- mpv Direct3D 11 render API: <https://github.com/mpv-player/mpv/blob/master/include/mpv/render_d3d11.h>
- GStreamer `playbin3` stream selection, A/V offset, and audio-stream-combiner behavior: <https://gstreamer.freedesktop.org/documentation/playback/playbin3.html>
- GStreamer `SELECT_STREAMS` event: <https://gstreamer.freedesktop.org/documentation/gstreamer/gstevent.html#gst-event-new-select-streams>
- GStreamer seek event and seek flags: <https://gstreamer.freedesktop.org/documentation/gstreamer/gstevent.html#gst-event-new-seek>
- GStreamer `audiomixer` synchronization, input pads, mute, and volume: <https://gstreamer.freedesktop.org/documentation/audiomixer/audiomixer.html>
- GStreamer Windows D3D11 H.264, H.265, and AV1 decoder plug-ins: <https://gstreamer.freedesktop.org/documentation/d3d11/d3d11h264dec.html>, <https://gstreamer.freedesktop.org/documentation/d3d11/d3d11h265dec.html>, and <https://gstreamer.freedesktop.org/documentation/d3d11/d3d11av1dec.html>
- GStreamer Windows runtime/development installation and packaging: <https://gstreamer.freedesktop.org/documentation/installing/on-windows.html> and <https://gstreamer.freedesktop.org/documentation/deploying/windows.html>
- GStreamer Linux packages: <https://gstreamer.freedesktop.org/documentation/installing/on-linux.html>
- FFmpeg demux/decode and seek APIs (`av_seek_frame`, which seeks to a keyframe): <https://ffmpeg.org/doxygen/trunk/group__lavf__decoding.html>
- FFmpeg `amix` filter for combining decoded audio streams: <https://ffmpeg.org/ffmpeg-filters.html#amix>
- FFmpeg hardware device types and frame transfer APIs: <https://ffmpeg.org/doxygen/trunk/hwcontext_8h.html>
- FFmpeg codec and decoder list (depends on the exact build configuration): <https://ffmpeg.org/ffmpeg-codecs.html>
- FFmpeg hardware decode example: <https://github.com/FFmpeg/FFmpeg/blob/master/doc/examples/hw_decode.c>

## Headless egui interaction gate

The egui project includes **`egui_kittest`**, a first-party UI testing crate based on AccessKit. Its `Harness::new_ui` runs a UI directly, lets tests query widgets by accessible labels and drive actions such as clicking a checkbox, then advances frames and checks the resulting accessibility state. Optional `wgpu` plus `snapshot` features enable image snapshots. This supports a headless gate for navigation, dialogs, settings controls, editor selection/drag/resize logic, keyboard actions, and accessible labels without opening a native window.

Recommended UI gates:

1. Put editing and playback state transitions behind ordinary Rust models. Unit-test seeking, segment bounds, selected audio tracks, and gain state without a window.
2. Use `egui_kittest` to drive pages and controls through accessible widget names, and add snapshots for stable major screens. Explicitly label icon-only controls so they remain findable by tests and assistive technology.
3. Keep a Windows integration gate for the actual HWND/render path, file dialogs, global hotkeys, mpv/GStreamer decoder behavior, GPU output, audio device output, and 4K/high-frame-rate playback. The headless harness does not exercise those OS/media surfaces.
4. Run `rust-anything gate` for every migrated logic crate, using recorded C# cases, and run app-level replay where Rust Anything can characterize a CLI/server boundary. A successful egui harness does not replace the unit gate or the Windows media smoke gate.

### UI test sources

- First-party egui_kittest README and examples: <https://github.com/emilk/egui/blob/master/crates/egui_kittest/README.md>
- egui_kittest API docs: <https://docs.rs/egui_kittest/latest/egui_kittest/>
- egui `RawInput` events supplied to a frame (pointer/keyboard input without a native window): <https://docs.rs/egui/latest/egui/struct.RawInput.html>
- egui `Context` frame execution and output API: <https://docs.rs/egui/latest/egui/struct.Context.html>

## Semantic and implementation risks

- Match the existing seek/segment boundary rules, selection and multi-select behavior, zoom anchoring, drag cancellation, undo/save behavior, hotkeys, and timing precision in the video editor.
- Preserve synchronization between picture and multiple audio tracks, per-track mute/solo/volume, playback speed, and seeking. Frame scheduling and audio clock drift will need explicit tests.
- Recreate current UI states and interactions without depending on browser layout, DOM event ordering, HTML video controls, Web Audio scheduling, or CSS theme variables.
- Preserve existing settings and media path conventions while replacing the renderer and UI event transport. The local protocols are compatibility boundaries, not implementation details to redesign silently.
- Verify Windows-specific window behavior, global hotkeys, system tray, file dialogs, monitor/device enumeration, DPI scaling, and update/restart flows before planning Linux parity.
