#!/usr/bin/env bash
# Builds target/release/bundle/NewVim.app (pre-alpha, ad-hoc signed, not notarized).
# Usage: scripts/bundle_mac.sh [--skip-build] [--with-tailscale]
#   --with-tailscale  also bundle the newvim-tsnet helper (ADR 0005, D029); needs Go.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

skip_build="" with_tailscale=""
for arg in "$@"; do
  case "$arg" in
    --skip-build) skip_build=1 ;;
    --with-tailscale) with_tailscale=1 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

[[ -n "$skip_build" ]] || cargo build --release --locked -p newvim

version="$(sed -n 's/^version = "\(.*\)"/\1/p' crates/newvim/Cargo.toml | head -1)"
app="$root/target/release/bundle/NewVim.app"
work="$root/target/release/bundle/work"
rm -rf "$app" "$work"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/AppIcon.icon/Assets"

cp target/release/newvim "$app/Contents/MacOS/newvim"
if [[ -n "$with_tailscale" ]]; then
  # The app looks for the helper beside its own executable.
  scripts/build_tsnet_helper.sh
  cp "target/helpers/$(go env GOOS)-$(go env GOARCH)/newvim-tsnet" "$app/Contents/MacOS/newvim-tsnet"
fi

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

  <key>CFBundleURLTypes</key>
  <array>
    <dict>
      <key>CFBundleURLName</key><string>NewVim settings link</string>
      <key>CFBundleURLSchemes</key><array><string>newvim</string></array>
    </dict>
  </array>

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

codesign --force --deep --sign - "$app"
codesign --verify --strict "$app"
echo "built $app ($version)"
