# Port map: Segra

3 of 51 units have a Rust port; no original changed since it was recorded.

## Ports

| Unit | Crate | In Rust | Kept in the original | Cases | Last diff | Original | Last change |
| --- | --- | --- | --- | ---: | ---: | --- | --- |
| `HotkeyBroker/Segra.Hotkeys/Authenticode.cs` | `rust/authenticode-rs` | `IsSignedLike`, `GetSignerThumbprint`, `HasValidSignature` | - | 356 | 356/356 | unchanged | none |
| `HotkeyBroker/Segra.Hotkeys/HotkeyPollerState.cs` | `rust/hotkey-poller-rs` | `Replay` | - | 231 | 231/231 | unchanged | none |
| `HotkeyBroker/Segra.Hotkeys/HotkeyProtocol.cs` | `rust/hotkey-protocol-rs` | `PipeNameForSession` | `WriteBindings`, `ReadBindings`, `WriteMessage`, `ReadMessage`, `WriteFired` | 30 | 30/30 | unchanged | none |

## Not ported yet

In the order `analyze` suggests.

| Unit | Status | Lines | Exports | Readiness |
| --- | --- | ---: | ---: | ---: |
| `HotkeyBroker/Segra.Hotkeys/Program.cs` | ready | 63 | 0 | 96 |
| `Backend/Windows/Power/` | ready | 57 | 0 | 96 |
| `HotkeyBroker/Segra.Hotkeys/HotkeyPollerNative.cs` | ready | 100 | 0 | 85 |
| `Properties/` | ready | 61 | 0 | 92 |
| `Backend/Games/GrandTheftAuto/` | ready | 20 | 0 | 96 |
| `Backend/Games/RocketLeague/` | ready | 19 | 0 | 96 |
| `Backend/Games/Wardogs/` | ready | 20 | 0 | 96 |
| `Backend/Windows/WebView2/` | caution | 34 | 1 | 92 |
| `HotkeyBroker/Segra.Hotkeys/BrokerServer.cs` | ready | 183 | 0 | 74 |
| `HotkeyBroker/Segra.Hotkeys/HotkeyPoller.cs` | ready | 20 | 0 | 95 |
| `HotkeyBroker/Segra.Hotkeys/NativeMethods.cs` | ready | 36 | 0 | 91 |
| `Backend/Games/RunescapeDragonwilds/` | ready | 25 | 0 | 92 |
| `Backend/Platform/` | ready | 98 | 0 | 79 |
| `HotkeyBroker/Segra.Hotkeys/BrokerLog.cs` | ready | 38 | 0 | 88 |
| `Backend/Games/Minecraft/` | ready | 152 | 0 | 69 |
| `Backend/Games/Rust/` | ready | 156 | 0 | 67 |
| `Backend/Windows/Codecs/` | ready | 48 | 0 | 79 |
| `Backend/Games/LeagueOfLegends/` | ready | 294 | 0 | 67 |
| `Backend/Windows/Audio/` | ready | 86 | 0 | 64 |
| `Backend/Windows/Watchers/` | ready | 46 | 0 | 77 |
| `Backend/Games/Pubg/` | ready | 270 | 0 | 54 |
| `Backend/Games/WarThunder/` | ready | 308 | 0 | 51 |
| `Backend/Games/ModernWarfare4/` | caution | 362 | 0 | 29 |
| `Backend/Auth/` | caution | 234 | 3 | 59 |
| `Backend/Games/Dota2/` | ready | 434 | 0 | 54 |
| `Backend/Games/Fortnite/` | ready | 275 | 0 | 51 |
| `Backend/Games/Valorant/` | caution | 239 | 0 | 36 |
| `Backend/Windows/Input/` | ready | 321 | 0 | 53 |
| `Backend/Games/TheFinals/` | caution | 215 | 0 | 43 |
| `Backend/Games/CounterStrike2/` | caution | 421 | 0 | 48 |
| `Backend/Windows/Input/HotkeyBroker/` | caution | 463 | 0 | 44 |
| `Backend/Games/Battlefield6/` | caution | 243 | 0 | 20 |
| `Backend/Games/Deadlock/` | caution | 233 | 0 | 29 |
| `Backend/Games/Overwatch/` | caution | 388 | 0 | 19 |
| `Backend/Api/` | caution | 575 | 0 | 30 |
| `Backend/Platform/Windows/` | caution | 654 | 0 | 23 |
| `Backend/Windows/Storage/` | caution | 503 | 3 | 10 |
| `Backend/Shared/` | caution | 620 | 27 | 10 |
| `Backend/Games/SteamTimeline/` | caution | 695 | 0 | 0 |
| `Backend/Games/RainbowSixSiege/` | caution | 607 | 0 | 4 |
| `Backend/Core/` | caution | 1417 | 4 | 7 |
| `Backend/Media/` | caution | 7408 | 31 | 0 |
| `Backend/Games/` | caution | 2640 | 25 | 0 |
| `Backend/Platform/Linux/` | caution | 1251 | 0 | 0 |
| `Backend/App/` | caution | 4814 | 20 | 0 |
| `Backend/Windows/Display/` | caution | 1290 | 14 | 0 |
| `Backend/Recorder/` | caution | 5024 | 30 | 0 |
| `Backend/Core/Models/` | caution | 2221 | 1 | 0 |

Regenerate with `rust-anything map /workspace/Segra --write`. Commit this file: when the original changes upstream, the next map marks every port whose recording it outdated.
