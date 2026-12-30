#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
toolchain="${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$toolchain/aarch64-linux-android26-clang"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$toolchain/x86_64-linux-android26-clang"
for pair in x86_64:x86_64 aarch64:arm64-v8a; do
    target="${pair%:*}-linux-android"
    dest="apps/android/app/src/main/jniLibs/${pair#*:}"
    cargo build --locked --target "$target" -p veyra-android
    mkdir -p "$dest"
    "$toolchain/llvm-strip" -o "$dest/libveyra_android.so" "${CARGO_TARGET_DIR:-target}/$target/debug/libveyra_android.so"
done
