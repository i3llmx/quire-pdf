#!/usr/bin/env bash
# Builds "Quire PDF.app" for Apple silicon and Intel, and a disk image. Needs a Mac with Xcode's command line tools and Rust.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=12.0
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
vendor=vendor/pdfium-mac
if [ ! -f $vendor/lib/libpdfium.dylib ]; then
  mkdir -p $vendor
  curl -fsSL "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-mac-univ.tgz" | tar -xz -C $vendor
fi
export RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=quire"
target=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
for t in aarch64-apple-darwin x86_64-apple-darwin; do rustup target add $t; cargo build --release --locked --target $t; done
app="dist/mac/Quire PDF.app"
rm -rf dist/mac; mkdir -p "$app/Contents/"{MacOS,Resources,Frameworks}
lipo -create -output "$app/Contents/MacOS/quire" $target/{aarch64,x86_64}-apple-darwin/release/quire
cp $vendor/lib/libpdfium.dylib "$app/Contents/Frameworks/"
cp LICENSE THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
for i in icon document; do
  set=$(mktemp -d)/$i.iconset; mkdir -p "$set"
  # Mac icons leave a margin around the artwork.
  sips -z 840 840 assets/$i-1024.png --out "$set/a.png" >/dev/null; sips --padToHeightWidth 1024 1024 "$set/a.png" --out "$set/b.png" >/dev/null
  for s in 16 32 128 256 512; do sips -z $s $s "$set/b.png" --out "$set/icon_${s}x$s.png" >/dev/null; sips -z $((s*2)) $((s*2)) "$set/b.png" --out "$set/icon_${s}x$s@2x.png" >/dev/null; done
  rm "$set/a.png" "$set/b.png"; iconutil -c icns "$set" -o "$app/Contents/Resources/$i.icns"
done
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Quire PDF</string>
  <key>CFBundleDisplayName</key><string>Quire PDF</string>
  <key>CFBundleIdentifier</key><string>io.github.i3llmx.quire</string>
  <key>CFBundleExecutable</key><string>quire</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>MIT licence</string>
  <key>CFBundleDocumentTypes</key><array><dict>
    <key>CFBundleTypeName</key><string>PDF document</string>
    <key>CFBundleTypeRole</key><string>Editor</string>
    <key>LSHandlerRank</key><string>Alternate</string>
    <key>CFBundleTypeIconFile</key><string>document</string>
    <key>LSItemContentTypes</key><array><string>com.adobe.pdf</string></array>
  </dict></array>
</dict></plist>
PLIST
# Without an Apple developer certificate this is an "ad hoc" signature: the app runs, but macOS asks the user to allow it once.
identity=${QUIRE_SIGN_IDENTITY:--}
codesign --force --sign "$identity" "$app/Contents/Frameworks/libpdfium.dylib"
codesign --force --sign "$identity" "$app"
codesign --verify --deep --strict "$app"
ln -s /Applications dist/mac/Applications
hdiutil create -quiet -volname "Quire PDF" -srcfolder dist/mac -ov -format UDZO dist/QuirePDF.dmg
ls -la dist/*.dmg; lipo -info "$app/Contents/MacOS/quire"
