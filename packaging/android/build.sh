#!/usr/bin/env bash
# Builds the Android APK: cargo-ndk for the Rust library, then Gradle for the GameActivity app,
# lumina's ExoPlayer bridge (taken from the pinned lumina checkout) and the signing.
# Output: target/android/tunebench.apk, target/android/tunebench-debug.apk (debug only)
# and target/android/tunebench-debug.json.
#
#   ABI=arm64-v8a       the device ABI (default), or x86_64 for the emulator
#   RELEASE=1           release build, not debuggable
#   KEYSTORE / KEYSTORE_PASS / KEY_PASS / KEY_ALIAS   sign with this key; the debug key otherwise
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
export ANDROID_HOME=$SDK
export ANDROID_NDK_ROOT=${ANDROID_NDK_ROOT:-$(ls -d "$SDK"/ndk/* | sort -V | tail -1)}
export ANDROID_NDK_HOME=$ANDROID_NDK_ROOT
BT=$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)
OUT=$ROOT/target/android
PACKAGE=io.v0l.tunebench
GRADLE_DIR=$ROOT/packaging/android
if [ -n "${RELEASE:-}" ]; then FLAG=--release; TASK=assembleRelease; VARIANT=release; else FLAG=; TASK=assembleDebug; VARIANT=debug; fi
ABI=${ABI:-arm64-v8a}
case "$ABI" in arm64-v8a|x86_64) ;; *) echo "ABI must be arm64-v8a or x86_64, not $ABI" >&2; exit 1 ;; esac

JNI=$ROOT/target/android-jni
rm -rf "$JNI"
LLVM=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64
SYSROOT=$LLVM/sysroot
case "$ABI" in arm64-v8a) TRIPLE=aarch64-linux-android ;; x86_64) TRIPLE=x86_64-linux-android ;; esac
CLANG_INCLUDE=$(ls -d "$LLVM"/lib/clang/*/include | sort -V | tail -1)
export LIBCLANG_PATH=${LIBCLANG_PATH:-$(ls -d /usr/lib/llvm-*/lib | sort -V | tail -1)}
export BINDGEN_EXTRA_CLANG_ARGS="--target=${TRIPLE}26 -isysroot $SYSROOT -I$SYSROOT/usr/include -I$SYSROOT/usr/include/$TRIPLE -I$CLANG_INCLUDE"
cargo ndk --platform 26 -t "$ABI" -o "$JNI" build --lib -p tunebench $FLAG
LIB=$JNI/$ABI/libtunebench.so
[ -f "$LIB" ] || { echo "cargo ndk did not produce $LIB" >&2; exit 1; }

JNILIBS=$GRADLE_DIR/app/src/main/jniLibs
rm -rf "$JNILIBS"
mkdir -p "$JNILIBS/$ABI"
cp "$LIB" "$JNILIBS/$ABI/libtunebench.so"

LUMINA_REV=$(sed -n 's/.*lumina-video.git", rev = "\([0-9a-f]*\)".*/\1/p' crates/tunebench/Cargo.toml | head -1)
LUMINA_DIR=$(ls -d "$HOME"/.cargo/git/checkouts/lumina-video-*/"${LUMINA_REV:0:7}" | head -1)
[ -d "$LUMINA_DIR/android/lumina-video-bridge" ] || { echo "no lumina checkout for $LUMINA_REV" >&2; exit 1; }
export LUMINA_BRIDGE_DIR=$LUMINA_DIR/android/lumina-video-bridge
printf 'sdk.dir=%s\n' "$SDK" > "$GRADLE_DIR/local.properties"

VERSION=$(cargo pkgid -p tunebench | sed 's/.*[#@]//')
export VERSION_NAME=$VERSION
if [ -n "${KEYSTORE:-}" ]; then
    export KEYSTORE_FILE=$KEYSTORE KEYSTORE_PASSWORD=${KEYSTORE_PASS:?} KEY_PASSWORD=${KEY_PASS:-$KEYSTORE_PASS}
    export KEY_ALIAS=${KEY_ALIAS:-}
fi
(cd "$GRADLE_DIR" && ./gradlew --no-daemon ":app:$TASK")

rm -rf "$OUT"; mkdir -p "$OUT"
BUILT=$(ls "$GRADLE_DIR"/app/build/outputs/apk/"$VARIANT"/*.apk | head -1)
"$BT/zipalign" -f -p 4 "$BUILT" "$OUT/aligned.apk"
if [ -n "${KEYSTORE:-}" ]; then
    "$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass "pass:${KEYSTORE_PASS:?}" \
        --key-pass "pass:${KEY_PASS:-$KEYSTORE_PASS}" \
        ${KEY_ALIAS:+--ks-key-alias "$KEY_ALIAS"} --out "$OUT/tunebench.apk" "$OUT/aligned.apk"
else
    "$BT/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
        --key-pass pass:android --out "$OUT/tunebench.apk" "$OUT/aligned.apk"
fi
rm -f "$OUT/tunebench.apk.idsig" "$OUT/aligned.apk"

LISTING=$(unzip -l "$OUT/tunebench.apk")
grep -q "lib/$ABI/libtunebench.so" <<<"$LISTING" || { echo "APK has no native library" >&2; exit 1; }
grep -q "classes.*dex" <<<"$LISTING" || { echo "APK has no code, the activity and the ExoPlayer bridge are missing" >&2; exit 1; }
BADGING=$("$BT/aapt2" dump badging "$OUT/tunebench.apk")
grep -q "application-icon-[0-9]*:'res/" <<<"$BADGING" || { echo "APK has no launcher icon" >&2; exit 1; }
if [ -n "${RELEASE:-}" ]; then
    ! grep -q 'application-debuggable' <<<"$BADGING" || { echo "release APK is debuggable" >&2; exit 1; }
else
    cp "$OUT/tunebench.apk" "$OUT/tunebench-debug.apk"
    SHA=$(sha256sum "$OUT/tunebench-debug.apk" | cut -d' ' -f1)
    SIZE=$(stat -c %s "$OUT/tunebench-debug.apk")
    CODE=$(sed -n "s/.*versionCode='\([0-9]*\)'.*/\1/p" <<<"$BADGING" | head -1)
    printf '{"package":"%s","version":"%s","versionCode":%s,"abi":"%s","sha256":"%s","size":%s,"resolver":"native-then-yt-dlp"}\n' \
        "$PACKAGE" "$VERSION" "$CODE" "$ABI" "$SHA" "$SIZE" > "$OUT/tunebench-debug.json"
fi
echo "built $OUT/tunebench.apk"
