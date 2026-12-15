#!/usr/bin/env bash
# Builds the Rust engine as an XCFramework and regenerates the Swift bindings.
# Needs: macOS with Xcode, and
#        `rustup target add aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios`.
set -euo pipefail
cd "$(dirname "$0")/.."
for t in aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios; do
  cargo build --release -p leap-ffi --target "$t"
done
cargo build -p leap-ffi
gen=apps/ios/Lifelink/Generated
cargo run -q -p leap-ffi --bin uniffi-bindgen -- generate \
  --library target/debug/libleap_ffi.dylib --language swift --out-dir "$gen"
hdr=$(mktemp -d)
cp "$gen/leap_ffiFFI.h" "$hdr/"
cp "$gen/leap_ffiFFI.modulemap" "$hdr/module.modulemap"
mkdir -p target/ios-sim
lipo -create target/aarch64-apple-ios-sim/release/libleap_ffi.a target/x86_64-apple-ios/release/libleap_ffi.a \
  -output target/ios-sim/libleap_ffi.a
rm -rf apps/ios/LeapFFI.xcframework
xcodebuild -create-xcframework \
  -library target/aarch64-apple-ios/release/libleap_ffi.a -headers "$hdr" \
  -library target/ios-sim/libleap_ffi.a -headers "$hdr" \
  -output apps/ios/LeapFFI.xcframework
echo "Done. Run 'xcodegen' in apps/ios, open Lifelink.xcodeproj, and run on two or more iPhones."
