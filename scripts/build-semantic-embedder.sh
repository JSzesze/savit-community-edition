#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -m)" == arm64 ]] || exit 0
case "${SAVIT_BUILD_PROFILE:-release}" in
  release) profile=release; optimization=-O2 ;;
  debug) profile=debug; optimization=-O0 ;;
  *) printf '%s\n' 'SAVIT_BUILD_PROFILE must be release or debug.' >&2; exit 2 ;;
esac
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
if [[ "$target_dir" != /* ]]; then target_dir="$PWD/$target_dir"; fi
runtime="$target_dir/semantic-runtime/0.20.0"
mkdir -p "$runtime" "$target_dir/$profile"
library="$runtime/liblitert-lm.dylib"
if [[ ! -f "$library" ]]; then
  scratch="$(mktemp -d "$runtime/download.XXXXXX")"
  trap 'rm -rf "$scratch"' EXIT
  curl --fail --location --silent --show-error --retry 2 --max-time 180 \
    'https://files.pythonhosted.org/packages/fb/d8/a9b581c3a2b7d370747c1a968c3025866fa84b0311ef232966d7c0c92f8b/litert_lm_api-0.20.0-py3-none-macosx_12_0_arm64.whl' \
    -o "$scratch/runtime.whl"
  printf '%s  %s\n' '3f2464a9ef847c6ed0eff8dbd288247810fa4ed145a6b1231e86dd6185b47ff8' "$scratch/runtime.whl" | shasum -a 256 -c -
  unzip -p "$scratch/runtime.whl" litert_lm/liblitert-lm.dylib > "$scratch/liblitert-lm.dylib"
  curl --fail --location --silent --show-error --retry 2 --max-time 60 \
    'https://raw.githubusercontent.com/google-ai-edge/LiteRT-LM/v0.20.0/LICENSE' -o "$scratch/LICENSE"
  printf '%s  %s\n' 'c71d239df91726fc519c6eb72d318ec65820627232b2f796219e87dcf35d0ab4' "$scratch/LICENSE" | shasum -a 256 -c -
  install_name_tool -id @rpath/liblitert-lm.dylib "$scratch/liblitert-lm.dylib"
  codesign --force --sign - "$scratch/liblitert-lm.dylib"
  cp "$scratch/LICENSE" "$runtime/LICENSE"
  mv "$scratch/liblitert-lm.dylib" "$library"
fi
cp "$library" "$target_dir/$profile/liblitert-lm.dylib"
xcrun --sdk macosx clang -Wall -Wextra -Werror "$optimization" \
  -target arm64-apple-macos14.0 -Wl,-rpath,@loader_path -Wl,-rpath,@loader_path/../Frameworks \
  native/semantic-embedder/main.c "$library" -o "$target_dir/$profile/savit-semantic-embedder"
