#!/usr/bin/env bash
# Builds the Rust engine for each Android processor and fetches the matching PDFium.
# Needs Rust, cargo-ndk (cargo install cargo-ndk) and the Android NDK. Usage: android/build-native.sh [abi…]
set -euo pipefail
cd "$(dirname "$0")/.."
out=android/app/src/main/jniLibs
abis=("$@"); [ ${#abis[@]} -gt 0 ] || abis=(arm64-v8a armeabi-v7a x86_64)
for abi in "${abis[@]}"; do
  case $abi in
    arm64-v8a) triple=aarch64-linux-android; pdf=arm64;;
    armeabi-v7a) triple=armv7-linux-androideabi; pdf=arm;;
    x86_64) triple=x86_64-linux-android; pdf=x64;;
    *) echo "unknown processor $abi"; exit 1;;
  esac
  rustup target add $triple
  # Android 15 needs libraries aligned to 16 KB pages; keep build folders out of the finished file.
  export RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384 --remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=quire"
  cargo ndk -t $abi -P 26 -o $out build --release -p quire-mobile --locked
  curl -fsSL "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F8230/pdfium-android-$pdf.tgz" | tar -xz -C $out/$abi --strip-components=1 lib/libpdfium.so
done
cp THIRD-PARTY-NOTICES.txt android/app/src/main/assets/notices.txt # shown from About
ls -la $out/*
