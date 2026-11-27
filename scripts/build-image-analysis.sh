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
foundation_args=()
if (( ${sdk_version%%.*} >= 27 )); then
  foundation_args=(-DSAVIT_FOUNDATION_IMAGE_DESCRIPTIONS -Xlinker -weak_framework -Xlinker FoundationModels)
fi
xcrun --sdk macosx swiftc -parse-as-library -swift-version 5 \
  -target "$(uname -m)-apple-macos13.0" "$optimization" ${foundation_args[@]+"${foundation_args[@]}"} \
  native/image-analysis/main.swift -o "$target_dir/$profile/savit-image-analysis"
printf '%s\n' "$target_dir/$profile/savit-image-analysis"
