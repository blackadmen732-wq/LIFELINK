#!/usr/bin/env bash
# Builds the Rust engine for Android and regenerates the Kotlin bindings.
# Needs: Android NDK (ANDROID_NDK_HOME), `cargo install cargo-ndk`, and
#        `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android`.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 \
  -o apps/android/app/src/main/jniLibs build --release -p leap-ffi
# Bindings come from an unstripped host build (release strips symbols UniFFI reads).
cargo build -p leap-ffi
ext=so; [[ "$(uname)" == Darwin ]] && ext=dylib
cargo run -q -p leap-ffi --bin uniffi-bindgen -- generate \
  --library "target/debug/libleap_ffi.$ext" --language kotlin \
  --out-dir apps/android/app/src/main/java
echo "Done. Open apps/android in Android Studio and run on two or more phones."
