#!/usr/bin/env bash
# Builds target/release/bundle/NewVim.app (pre-alpha, ad-hoc signed, not notarized).
# Usage: scripts/bundle_mac.sh [--skip-build] [--remote-servers-dir DIR]
set -euo pipefail

skip_build=false
remote_servers_dir=""
while (( $# > 0 )); do
  case "$1" in
    --skip-build)
      skip_build=true
      shift
      ;;
    --remote-servers-dir)
      if (( $# < 2 )) || [[ -z "$2" ]]; then
        echo "Usage: $0 [--skip-build] [--remote-servers-dir DIR]" >&2
        exit 2
      fi
      remote_servers_dir="$2"
      shift 2
      ;;
    *)
      echo "Usage: $0 [--skip-build] [--remote-servers-dir DIR]" >&2
      exit 2
      ;;
  esac
done

if [[ -n "$remote_servers_dir" && "$remote_servers_dir" != /* ]]; then
  remote_servers_dir="$PWD/$remote_servers_dir"
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

[[ "$skip_build" == true ]] || cargo build --release --locked -p newvim

version="$(sed -n 's/^version = "\(.*\)"/\1/p' crates/newvim/Cargo.toml | head -1)"
app="$root/target/release/bundle/NewVim.app"
work="$root/target/release/bundle/work"
rm -rf "$app" "$work"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/AppIcon.icon/Assets"

cp target/release/newvim "$app/Contents/MacOS/newvim"

# Light (Cream) and dark (Graphite) icon via an Icon Composer .icon, compiled by actool.
# The brand PNGs carry their own plate inside a 100px transparent margin; crop it so the
# art fills the system mask instead of sitting on a second plate.
for m in light dark; do
  src=docs/design/brand/app-icon-1024.png
  [[ $m == dark ]] && src=docs/design/brand/app-icon-dark-1024.png
  sips -c 824 824 "$src" --out "$work/AppIcon.icon/Assets/$m.png" >/dev/null
  sips -z 1024 1024 "$work/AppIcon.icon/Assets/$m.png" >/dev/null
done
cat > "$work/AppIcon.icon/icon.json" <<'EOF'
{"groups":[{"layers":[
 {"image-name":"dark.png","name":"dark","hidden-specializations":[{"value":true},{"appearance":"dark","value":false}]},
 {"image-name":"light.png","name":"light","hidden-specializations":[{"value":false},{"appearance":"dark","value":true}]}
]}],"supported-platforms":{"squares":["macOS"]}}
EOF
# actool resolves relative paths against its daemon's cwd, so every path here is absolute.
if xcrun actool "$work/AppIcon.icon" --compile "$app/Contents/Resources" --platform macosx \
     --minimum-deployment-target 12.0 --app-icon AppIcon \
     --output-partial-info-plist "$work/partial.plist" >/dev/null \
   && [[ -f "$app/Contents/Resources/Assets.car" ]]; then
  echo "icon: light + dark (Assets.car)"
else
  cp docs/design/brand/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"
  echo "icon: actool failed, light-only AppIcon.icns" >&2
fi

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>NewVim</string>
  <key>CFBundleDisplayName</key><string>NewVim</string>
  <key>CFBundleIdentifier</key><string>dev.newvim.NewVim.prealpha</string>
  <key>CFBundleExecutable</key><string>newvim</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundleIconName</key><string>AppIcon</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>NSHighResolutionCapable</key><true/>

  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Text and source files</string>
      <key>CFBundleTypeRole</key><string>Editor</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.plain-text</string>
        <string>public.source-code</string>
        <string>net.daringfireball.markdown</string>
      </array>
    </dict>
    <dict>
      <key>CFBundleTypeName</key><string>Images</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key><array><string>public.image</string></array>
    </dict>
  </array>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist" >/dev/null
rm -rf "$work"

if [[ -n "$remote_servers_dir" ]]; then
  channel="$(tr -d '[:space:]' < crates/newvim/RELEASE_CHANNEL)"
  channel="${ZED_RELEASE_CHANNEL:-$channel}"
  commit="$(git rev-parse HEAD)"
  case "$channel" in
    dev|nightly) expected_server_version="$commit" ;;
    *) expected_server_version="$version" ;;
  esac
  python3 scripts/package_remote_servers.py verify \
    --dir "$remote_servers_dir" \
    --expected-commit "$commit" \
    --expected-channel "$channel" \
    --expected-server-version "$expected_server_version"
  # Like Rex.app, bundle only the Mac servers; other hosts get a signed download.
  mkdir -p "$app/Contents/Resources/remote_servers"
  cp "$remote_servers_dir/manifest.json" "$remote_servers_dir"/newvim-remote-server-macos-*.gz \
    "$app/Contents/Resources/remote_servers/"
  echo "remote_servers: bundled verified macOS archives in Contents/Resources/remote_servers"
fi

codesign --force --deep --sign - "$app"
codesign --verify --strict "$app"
echo "built $app ($version)"
