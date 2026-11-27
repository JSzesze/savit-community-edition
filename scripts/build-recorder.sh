#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
case "${SAVIT_BUILD_PROFILE:-release}" in
  release) profile=release; optimization=-O ;;
  debug) profile=debug; optimization=-Onone ;;
  *) printf '%s\n' 'SAVIT_BUILD_PROFILE must be release or debug.' >&2; exit 2 ;;
esac
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
if [[ "$target_dir" != /* ]]; then target_dir="$PWD/$target_dir"; fi
mkdir -p "$target_dir/$profile"
sdk_version="$(xcrun --sdk macosx --show-sdk-version)"
processing=()
if (( ${sdk_version%%.*} >= 26 )); then
  processing=(-D SAVIT_LOCAL_MEETING -Xlinker -weak_framework -Xlinker Speech -Xlinker -weak_framework -Xlinker FoundationModels)
fi
xcrun swiftc -swift-version 5 -target "$(uname -m)-apple-macos13.0" "$optimization" \
  -framework AppKit -framework AVFoundation -framework ScreenCaptureKit \
  "${processing[@]}" \
  -Xlinker -sectcreate -Xlinker __TEXT -Xlinker __info_plist -Xlinker native/meeting-recorder/Info.plist \
  native/meeting-recorder/Archive.swift native/meeting-recorder/Capture.swift native/meeting-recorder/Transcription.swift native/meeting-recorder/LocalProcessing.swift native/meeting-recorder/main.swift \
  -o "$target_dir/$profile/savit-meeting-recorder"
printf '%s\n' "$target_dir/$profile/savit-meeting-recorder"
