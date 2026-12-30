#!/usr/bin/env bash
# 将同一套 Rust 转谱引擎打包为 Android APK
# ABI：arm64-v8a（主流真机）+ armeabi-v7a（老机型）+ x86_64（模拟器/ChromeOS）
# 依赖：ANDROID_HOME（含 platforms;android-34 与 build-tools;34.0.0）、Android NDK、Rust Android target
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ANDROID="${ANDROID_HOME:?请设置 ANDROID_HOME}"
NDK="${ANDROID_NDK_HOME:-$(find "$ANDROID" -maxdepth 2 -type d -name 'android-ndk-*' | head -n 1)}"
[ -n "$NDK" ] || { echo "未找到 Android NDK"; exit 1; }
BT="$ANDROID/build-tools/34.0.0"
JAR="$ANDROID/platforms/android-34/android.jar"
TC="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin"
BUILD="$ROOT/android/build"
rm -rf "$BUILD" && mkdir -p "$BUILD/gen" "$BUILD/classes" \
  "$BUILD/libs/lib/arm64-v8a" "$BUILD/libs/lib/armeabi-v7a" "$BUILD/libs/lib/x86_64"

export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TC/aarch64-linux-android24-clang"
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$TC/armv7a-linux-androideabi24-clang"
export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$TC/x86_64-linux-android24-clang"
(cd "$ROOT" && \
  cargo build --release --lib --target aarch64-linux-android && \
  cargo build --release --lib --target armv7-linux-androideabi && \
  cargo build --release --lib --target x86_64-linux-android)
cp "$ROOT/target/aarch64-linux-android/release/libcalcscore.so" "$BUILD/libs/lib/arm64-v8a/"
cp "$ROOT/target/armv7-linux-androideabi/release/libcalcscore.so" "$BUILD/libs/lib/armeabi-v7a/"
cp "$ROOT/target/x86_64-linux-android/release/libcalcscore.so" "$BUILD/libs/lib/x86_64/"

mkdir -p "$BUILD/compiled"
"$BT/aapt2" compile --dir "$ROOT/android/res" -o "$BUILD/compiled"
"$BT/aapt2" link \
  -o "$BUILD/base.apk" \
  -I "$JAR" \
  $(find "$BUILD/compiled" -name '*.flat') \
  --manifest "$ROOT/android/AndroidManifest.xml" \
  --java "$BUILD/gen" \
  --min-sdk-version 24 --target-sdk-version 34 \
  --version-code "${VERSION_CODE:-3}" --version-name "${VERSION_NAME:-1.0.2}"

javac --release 8 -cp "$JAR" -d "$BUILD/classes" \
  "$BUILD/gen/com/calcscore/app/R.java" \
  "$ROOT/android/src/com/calcscore/app/MainActivity.java" \
  "$ROOT/android/src/com/calcscore/app/AudioProvider.java" \
  "$ROOT/android/src/com/calcscore/app/ApkProvider.java"
"$BT/d8" --lib "$JAR" --min-api 24 --output "$BUILD/classes" \
  "$BUILD/classes/com/calcscore/app/"*.class

(cd "$BUILD/classes" && zip -q ../base.apk classes.dex)
(cd "$BUILD/libs" && zip -q ../base.apk lib/arm64-v8a/libcalcscore.so lib/armeabi-v7a/libcalcscore.so lib/x86_64/libcalcscore.so)
"$BT/zipalign" -p -f 4 "$BUILD/base.apk" "$BUILD/aligned.apk"

KS="$ROOT/android/calcscore.jks"
if [ ! -f "$KS" ]; then
  keytool -genkeypair -v -keystore "$KS" -storepass calcscore -keypass calcscore \
    -alias calcscore -keyalg RSA -keysize 2048 -validity 10000 \
    -dname "CN=CalcScore, OU=CalcScore, O=CalcScore, L=CN, ST=CN, C=CN" >/dev/null 2>&1
  echo "已生成新签名密钥：$KS"
else
  echo "复用既有签名密钥：$KS（可覆盖安装已装版本）"
fi
"$BT/apksigner" sign --ks "$KS" --ks-pass pass:calcscore --key-pass pass:calcscore \
  --out "$ROOT/calcscore.apk" "$BUILD/aligned.apk"
echo "APK 已生成：$ROOT/calcscore.apk"
