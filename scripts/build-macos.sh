#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
case "${SAVIT_BUILD_PROFILE:-release}" in
  release) cargo_profile=release; target_profile=release ;;
  debug) cargo_profile=dev; target_profile=debug ;;
  *) printf '%s\n' 'SAVIT_BUILD_PROFILE must be release or debug.' >&2; exit 2 ;;
esac
cargo_bin="${HOME}/.cargo/bin/cargo"
if [[ ! -x "$cargo_bin" ]]; then cargo_bin="$(command -v cargo)"; fi
"$cargo_bin" build --locked --profile "$cargo_profile"
bash scripts/build-recorder.sh
bash scripts/build-fluid-speech.sh
bash scripts/build-image-analysis.sh
bash scripts/build-semantic-embedder.sh
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
if [[ "$target_dir" != /* ]]; then target_dir="$PWD/$target_dir"; fi
bundle="$target_dir/Savit Offline.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp "$target_dir/$target_profile/savit-offline" "$bundle/Contents/MacOS/Savit Offline"
cp "$target_dir/$target_profile/savit-meeting-recorder" "$bundle/Contents/MacOS/Savit Meeting Recorder"
cp "$target_dir/$target_profile/savit-image-analysis" "$bundle/Contents/MacOS/Savit Image Analysis"
if [[ "$(uname -m)" == arm64 ]]; then
  cp "$target_dir/$target_profile/savit-fluid-speech" "$bundle/Contents/MacOS/"
  ditto "$target_dir/$target_profile/fluid-speech-licenses" "$bundle/Contents/Resources/Fluid Speech Licenses"
  codesign --force --sign - "$bundle/Contents/MacOS/savit-fluid-speech"
  mkdir -p "$bundle/Contents/Frameworks"
  cp "$target_dir/$target_profile/savit-semantic-embedder" "$bundle/Contents/MacOS/"
  cp "$target_dir/$target_profile/liblitert-lm.dylib" "$bundle/Contents/Frameworks/"
  cp "$target_dir/semantic-runtime/0.20.0/LICENSE" "$bundle/Contents/Resources/LiteRT-LM-LICENSE"
  codesign --force --sign - "$bundle/Contents/Frameworks/liblitert-lm.dylib"
  codesign --force --sign - "$bundle/Contents/MacOS/savit-semantic-embedder"
fi
cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Savit Offline</string>
<key>CFBundleDisplayName</key><string>Savit Offline</string>
<key>CFBundleIdentifier</key><string>now.savit.offline</string>
<key>CFBundleExecutable</key><string>Savit Offline</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleIconFile</key><string>Savit.icns</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSMicrophoneUsageDescription</key><string>Record your microphone for meetings you start in Savit.</string>
<key>NSScreenCaptureUsageDescription</key><string>Capture Mac audio so both sides of your meeting are recorded.</string>
</dict></plist>
PLIST
iconset="$target_dir/Savit.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/savit-icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" assets/savit-icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/Savit.icns"
codesign --force --sign - "$bundle/Contents/MacOS/Savit Meeting Recorder"
codesign --force --sign - "$bundle/Contents/MacOS/Savit Image Analysis"
codesign --force --deep --sign - "$bundle"
printf '%s\n' "$bundle"
