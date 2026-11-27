#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
case "${SAVIT_BUILD_PROFILE:-release}" in
  release) cargo_profile=release ;;
  debug) cargo_profile=dev ;;
  *) printf '%s\n' 'SAVIT_BUILD_PROFILE must be release or debug.' >&2; exit 2 ;;
esac
cargo_bin="${HOME}/.cargo/bin/cargo"
if [[ ! -x "$cargo_bin" ]]; then cargo_bin="$(command -v cargo)"; fi
bash scripts/build-recorder.sh
bash scripts/build-fluid-speech.sh
bash scripts/build-image-analysis.sh
bash scripts/build-semantic-embedder.sh
exec "$cargo_bin" run --locked --bin savit-offline --profile "$cargo_profile" -- "$@"
