#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -m)" == arm64 ]] || exit 0
case "${SAVIT_BUILD_PROFILE:-release}" in
  release|debug) profile="${SAVIT_BUILD_PROFILE:-release}" ;;
  *) printf '%s\n' 'SAVIT_BUILD_PROFILE must be release or debug.' >&2; exit 2 ;;
esac
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
if [[ "$target_dir" != /* ]]; then target_dir="$PWD/$target_dir"; fi
package=native/fluid-speech
scratch="$target_dir/fluid-speech-build"
swift_args=(--package-path "$package" --scratch-path "$scratch" -c release --disable-automatic-resolution)
xcrun swift build "${swift_args[@]}" --product savit-fluid-speech
bin_dir="$(xcrun swift build "${swift_args[@]}" --show-bin-path)"
mkdir -p "$target_dir/$profile/fluid-speech-licenses"
cp "$bin_dir/savit-fluid-speech" "$target_dir/$profile/savit-fluid-speech"
for dependency in "$scratch"/checkouts/*; do
  if [[ ! -d "$dependency" ]]; then continue; fi
  for notice in "$dependency"/LICENSE* "$dependency"/NOTICE*; do
    if [[ -f "$notice" ]]; then
      /usr/bin/install -m 0644 "$notice" "$target_dir/$profile/fluid-speech-licenses/$(basename "$dependency")-$(basename "$notice")"
    fi
  done
done
