#!/usr/bin/env bash
# Run only on the native Mac job, after installing the stable toolchain.
set -euo pipefail

sw_vers
uname -m
xcodebuild -version
sdk=$(xcrun --sdk macosx --show-sdk-version)
echo "macOS SDK $sdk"
rustc -vV

[[ $(uname -m) == arm64 && $(sw_vers -productVersion) == 27.* && $sdk == 27.* ]]
[[ $(xcodebuild -version) == "Xcode 27."* ]]
rustc -vV | grep -Fx 'host: aarch64-apple-darwin'
export MACOSX_DEPLOYMENT_TARGET=27.0
rustc --print deployment-target | grep -Fx 'MACOSX_DEPLOYMENT_TARGET=27.0' | tee -a "$GITHUB_ENV"
