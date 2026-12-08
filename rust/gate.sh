#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# The .NET SDK may be installed outside PATH in the cloud workspace.
if [[ -n "${DOTNET_ROOT:-}" && -x "$DOTNET_ROOT/dotnet" ]]; then
  export PATH="$DOTNET_ROOT:$PATH"
fi

hotkey_reference_project="$repo_root/rust/hotkey-protocol-rs/reference/HotkeyProtocolReference.csproj"
hotkey_reference_expected="$repo_root/rust/hotkey-protocol-rs/reference/reference-results.json"
if [[ -f "$hotkey_reference_project" ]]; then
  if ! command -v dotnet >/dev/null 2>&1; then
    echo "dotnet is required to verify the HotkeyProtocol reference vectors." >&2
    exit 1
  fi

  hotkey_reference_actual="$(mktemp)"
  trap 'rm -f "$hotkey_reference_actual"' EXIT
  dotnet run --project "$hotkey_reference_project" --configuration Release --no-launch-profile >"$hotkey_reference_actual"
  if ! cmp -s "$hotkey_reference_expected" "$hotkey_reference_actual"; then
    echo "HotkeyProtocol reference vectors are stale; regenerate reference-results.json from the C# source." >&2
    diff -u "$hotkey_reference_expected" "$hotkey_reference_actual" || true
    exit 1
  fi
  echo "HotkeyProtocol C# reference vectors match."
fi

mapfile -t port_configs < <(find "$repo_root/rust" -mindepth 2 -maxdepth 2 -name rust-anything.json -type f | sort)

if ((${#port_configs[@]} == 0)); then
  echo "No Rust Anything unit crates found under $repo_root/rust" >&2
  exit 1
fi

for config in "${port_configs[@]}"; do
  rust-anything gate "$(dirname "$config")"
done

# Unit gates leave separate Rust target trees behind. Free those caches before linking the
# native app's test binary; smaller developer containers can otherwise exhaust disk space.
rust-anything clean
for config in "${port_configs[@]}"; do
  unit_dir="$(dirname "$config")"
  if [[ -d "$unit_dir/target" ]]; then
    rm -rf "$unit_dir/target"
  fi
done

hotkey_smoke_project="$repo_root/rust/hotkey-poller-rs/reference/HotkeyPollerSmoke.csproj"
if [[ -f "$hotkey_smoke_project" ]]; then
  dotnet run --project "$hotkey_smoke_project" --configuration Release
fi

app_manifest="$repo_root/rust/app/Cargo.toml"
if [[ -f "$app_manifest" ]]; then
  cargo fmt --check --manifest-path "$app_manifest"
  cargo clippy --all-targets --manifest-path "$app_manifest" -- -D warnings
  cargo test --manifest-path "$app_manifest"
else
  echo "Native desktop app and UI checks pending: $app_manifest does not exist yet."
fi
