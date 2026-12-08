# Segra migration glossary

| Original term | Meaning in Segra | Planned Rust name |
| --- | --- | --- |
| Content | A saved recording, clip, session, highlight, or imported media item surfaced in the library | Content |
| Full session | A long continuous recording made by the replay-buffer/recording service | Session |
| Clip | A selected segment rendered into its own media file | Clip |
| Highlight | A clip or event selected as a notable moment, often with game-match metadata | Highlight |
| Segment | A start/end range selected from a source recording in the video editor | Segment |
| Bookmark | A timestamped event within a recording, such as a kill, death, goal, or manual mark | Bookmark |
| Replay buffer | OBS's rolling recording output from which Segra saves recent time ranges | ReplayBuffer |
| Game integration | A game-specific process/log/API/OCR monitor that emits bookmark events | GameIntegration |
| Hotkey broker | The signed UIAccess helper that forwards system-wide hotkeys for elevated games | HotkeyBroker |
| Frontend message | A local message from the backend to the UI over Segra's existing local transport | FrontendMessage |
| Settings | The persisted Segra configuration and per-game overrides | Settings |
| Capture profile | OBS source, encoder, audio-track, color-space, and replay configuration for a recording | CaptureProfile |
| Content folder | User-selected persistent location for sessions, clips, thumbnails, and metadata | ContentDirectory |

Keep these meanings stable. Add names as each unit is claimed; do not use one term for multiple content kinds.
