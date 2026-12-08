# Windows updates, versions, logging, and packaging

Scope: preserve Segra's Windows-first update feed, installed package identity, version behavior, and log contract while moving the application process to Rust. This research covers only update/version handling, logging, and Windows release packaging.

## Current behavior

- `Segra.csproj` references Velopack 1.2.161, NuGet.Versioning 8.0.0, Serilog 4.4.0, and Serilog.Sinks.Debug 3.0.0. The release workflows install `vpk` 1.2.161 and package the `Segra.exe` output with pack ID `Segra`, the existing icon/splash, and the WebView2/VC runtime frameworks. The Windows release pipeline signs the app binary and then the installer/package artifacts with SignPath. See [Segra.csproj](../../Segra.csproj), [create-release.yml](../../.github/workflows/create-release.yml), and [create-prerelease.yml](../../.github/workflows/create-prerelease.yml).
- `UpdateService` reads the installed Velopack version, falls back to the assembly version, then to `9.9.9` for an unversioned development build. It checks GitHub stable releases or GitHub prereleases according to `ReceiveBetaUpdates`, allows downgrades when changing feeds, suppresses a stable downgrade for a beta-installed version, and uses a one-hour check/release-notes cache plus a four-hour periodic check. Downloads report progress through the existing `UpdateProgress` frontend message. Release notes are fetched from GitHub's releases API, capped at 20 stable or 80 beta entries, and cached for one hour. See [UpdateService.cs](../../Backend/App/UpdateService.cs).
- Automatic installation waits for an idle state, stops an active recording, shuts down OBS and the hotkey broker, then applies and restarts minimized. The force-reinstall path downloads the exact current package from the selected feed. Velopack's activation and restart handling runs during application startup in `Program.Main`. See [UpdateService.cs](../../Backend/App/UpdateService.cs) and [Program.cs](../../Backend/App/Program.cs).
- File logs are written to `%AppData%/Segra/logs.log` as UTF-8 without a BOM. The custom sink redacts username path segments after formatting, flushes each event, and trims a file at 10 MiB down to roughly 8 MiB at a newline boundary. Startup also purges an oversized existing log. Debug output is enabled separately. See [Program.cs](../../Backend/App/Program.cs), [TrimmingFileSink.cs](../../Backend/App/TrimmingFileSink.cs), and [GeneralUtils.cs](../../Backend/Shared/GeneralUtils.cs).
- The release pipeline produces a per-user Velopack Windows installer, a stable app directory under `%LocalAppData%`, and update packages/manifests. Persistent state is already stored under roaming application data, outside the versioned app directory.

## Recommended Rust choices

### Velopack and release feeds

Keep Velopack for the Rust executable and installer. Velopack publishes an official cross-platform Rust crate; its Rust `UpdateManager` has GitHub sources, update checking/downloading, installed-version access, and apply-and-restart operations. `GithubSource::new(repo, token, prerelease)` directly matches Segra's stable/prerelease source selection. `UpdateOptions` exposes both `AllowVersionDowngrade` and `ExplicitChannel`, which are the channel-switching controls Segra needs. See the [Rust quick start](https://docs.velopack.io/getting-started/rust), [Velopack 1.2.161 Rust API](https://docs.rs/velopack/1.2.161/velopack/), [GithubSource](https://docs.rs/velopack/1.2.161/velopack/sources/struct.GithubSource.html), and [UpdateOptions](https://docs.rs/velopack/1.2.161/velopack/struct.UpdateOptions.html).

Call `VelopackApp::build().run()` at the very start of the Rust `main`; the Rust API says it may terminate or restart the process. Keep the current pack ID, GitHub repository, stable/beta release channels, release icon, installer identity, and code-signing workflow. Keep settings/logs/content outside the installed version directory. Velopack replaces the Windows `current` directory during updates and explicitly documents that application data must live elsewhere. See [Windows packaging](https://docs.velopack.io/packaging/operating-systems/windows), [update integration](https://docs.velopack.io/integrating/overview), and [preserved files](https://docs.velopack.io/integrating/preserved-files).

Velopack's Rust integration is suitable for a native Rust runtime, though the current documented `vpk` packaging tool still requires the .NET 8 SDK in the build environment. That is a release-toolchain dependency, not a dependency of the shipped Rust process. Re-evaluate the current `--framework webview2,vcredist143-x64` installer flags after the UI and target linker are fixed; the WebView2 runtime was needed by the existing UI, and the Rust target's VC runtime linkage needs its own build decision. Velopack's Windows docs recommend signing packages; retain the existing SignPath release step.

`self_update` is a viable Rust alternative for updating executables from GitHub and several other backends, and it documents multi-file updates. It would replace the current Velopack installer/feed/delta-package model, so it is a materially different release contract. Keep it as an option only if Segra decides to retire Velopack installers and manifests. See [`self_update`](https://docs.rs/self_update/latest/self_update/).

### Semantic versions

Use Velopack's `get_current_version()` for the installed package version; the Rust API returns its SemVer `Version` type. Use the [`semver` crate](https://docs.rs/semver/latest/semver/) for parsing and comparing release-note tags where needed, after preserving Segra's existing `v`/`V` prefix handling.

The source currently validates the portion before the first `-` in a release tag, then emits the full tag string. It does not validate the prerelease suffix. NuGet's version rules and Cargo's SemVer parser do not promise identical acceptance for every input. Record compatibility cases for ordinary `vX.Y.Z`, prerelease tags, leading zeroes, short/legacy versions, and malformed suffixes before replacing `NuGet.Versioning.SemanticVersion.TryParse`. Preserve the current odd acceptance behavior during the mechanical port; any cleanup should be a separate approved change. Sources: [NuGet package versioning](https://learn.microsoft.com/en-us/nuget/concepts/package-versioning), [`SemanticVersion.TryParse`](https://learn.microsoft.com/en-us/dotnet/api/nuget.versioning.semanticversion.tryparse?view=nuget-client-latest), and [`semver::Version`](https://docs.rs/semver/latest/semver/struct.Version.html).

### Logging

Use `tracing` for structured events and spans, with `tracing-subscriber` to format them. This maps better to Serilog's named event properties than plain string-only logging. Segra has a specific file contract, so retain a custom writer/formatter for the active `logs.log`: exact timestamp/level format, exception rendering, username redaction, UTF-8 append, and 10 MiB → 8 MiB newline-aligned trimming.

`tracing-appender` provides non-blocking writers and rolling appenders, but its built-in rotation is time-based. `flexi_logger` supports byte-size rotation and has a `trc` integration for `tracing`; its rotated-file set would differ from Segra's single actively trimmed log file. It is a useful candidate if the logging design permits numbered rotated logs. Sources: [`tracing`](https://docs.rs/tracing/latest/tracing/), [`tracing-subscriber`](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/), [`tracing-appender` rolling files](https://docs.rs/tracing-appender/latest/tracing_appender/rolling/), [`flexi_logger` rotation criteria](https://docs.rs/flexi_logger/latest/flexi_logger/enum.Criterion.html), and [`flexi_logger::trc`](https://docs.rs/flexi_logger/latest/flexi_logger/trc/).

The log gate should assert the path and byte limits, that trimming ends at a complete UTF-8 line, and that paths such as `/Users/name/...` and `C:\Users\name\...` are redacted while unrelated path components remain intact. `tracing` field formatting will not automatically reproduce Serilog's message-template rendering, so compare the old and new rendered file lines explicitly.

## Migration risks to track

1. Velopack startup must run before app initialization because it can restart or exit the process.
2. Beta/stable switching relies on downgrade support; the app's current stable-on-beta guard is additional application logic and must be ported around the Rust updater.
3. Automatic apply is gated on recording, OBS, background work, migration, and window state; Velopack does not supply this app-specific idle policy.
4. Release-note parsing has behavior that differs from strict SemVer parsing; cover it with recorded cases.
5. Preserve the data outside the update-owned install tree. Velopack replaces that tree during updates.
6. The active log file is treated as a support artifact. Retain its location and privacy redaction unless a compatibility decision changes them.
7. Native UI replacement may remove the WebView2 runtime requirement, but packaging and linker-runtime flags need verification on the Windows target before CI changes.

## Primary sources

- [Velopack Rust getting started](https://docs.velopack.io/getting-started/rust)
- [Velopack Rust crate 1.2.161](https://docs.rs/velopack/1.2.161/velopack/)
- [Velopack update sources](https://docs.velopack.io/integrating/update-sources)
- [Velopack switching channels](https://docs.velopack.io/integrating/switching-channels)
- [Velopack Windows packaging](https://docs.velopack.io/packaging/operating-systems/windows)
- [Velopack preserved files](https://docs.velopack.io/integrating/preserved-files)
- [Velopack signing](https://docs.velopack.io/packaging/signing)
- [NuGet package versioning](https://learn.microsoft.com/en-us/nuget/concepts/package-versioning)
- [`semver` crate](https://docs.rs/semver/latest/semver/)
- [`tracing` crate](https://docs.rs/tracing/latest/tracing/)
- [`tracing-subscriber`](https://docs.rs/tracing-subscriber/latest/tracing_subscriber/)
- [`tracing-appender` rolling file appender](https://docs.rs/tracing-appender/latest/tracing_appender/rolling/)
- [`flexi_logger` rotation](https://docs.rs/flexi_logger/latest/flexi_logger/enum.Criterion.html)
- [`self_update` crate](https://docs.rs/self_update/latest/self_update/)
