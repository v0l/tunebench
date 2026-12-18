#!/usr/bin/env bash
# Builds the Android APK with no Gradle: cargo-ndk for the Rust library, aapt2 for the manifest,
# zipalign and apksigner. The activity is the framework NativeActivity, so there is no Kotlin to
# compile. Output: target/android/tunebench.apk, target/android/tunebench-debug.apk (debug only)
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
JAR=$(ls -d "$SDK"/platforms/android-3[4-9]* 2>/dev/null | sort -V | tail -1)/android.jar
OUT=$ROOT/target/android
PACKAGE=io.v0l.tunebench
if [ -n "${RELEASE:-}" ]; then FLAG=--release; DEBUGGABLE=false; else FLAG=; DEBUGGABLE=true; fi
ABI=${ABI:-arm64-v8a}
case "$ABI" in arm64-v8a|x86_64) ;; *) echo "ABI must be arm64-v8a or x86_64, not $ABI" >&2; exit 1 ;; esac

JNI=$ROOT/target/android-jni
rm -rf "$JNI"
cargo ndk --platform 26 -t "$ABI" -o "$JNI" build --lib -p tunebench $FLAG
LIB=$JNI/$ABI/libtunebench.so
[ -f "$LIB" ] || { echo "cargo ndk did not produce $LIB" >&2; exit 1; }

rm -rf "$OUT"; mkdir -p "$OUT"
VERSION=$(cargo pkgid -p tunebench | sed 's/.*[#@]//')
IFS=. read -r MAJOR MINOR PATCH <<<"${VERSION%%[-+]*}"
CODE=$((MAJOR * 10000 + MINOR * 100 + PATCH))
sed "s/@DEBUGGABLE@/$DEBUGGABLE/" packaging/android/AndroidManifest.xml > "$OUT/AndroidManifest.xml"
mkdir -p "$OUT/compiled"
for png in packaging/android/res/*/*.png; do
    "$BT/aapt2" compile -o "$OUT/compiled" "$png"
done
"$BT/aapt2" link -o "$OUT/base.apk" -I "$JAR" --manifest "$OUT/AndroidManifest.xml" \
    --min-sdk-version 26 --target-sdk-version 34 \
    --version-code "$CODE" --version-name "$VERSION" \
    "$OUT"/compiled/*.flat
python3 - "$OUT" "$LIB" "$ABI" <<'PY'
import sys, zipfile
out, lib, abi = sys.argv[1:4]
with zipfile.ZipFile(f"{out}/base.apk", "a") as z:
    z.write(lib, f"lib/{abi}/libtunebench.so", zipfile.ZIP_STORED)
PY
"$BT/zipalign" -f -p 4 "$OUT/base.apk" "$OUT/aligned.apk"
if [ -n "${KEYSTORE:-}" ]; then
    "$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass "pass:${KEYSTORE_PASS:?}" \
        --key-pass "pass:${KEY_PASS:-$KEYSTORE_PASS}" \
        ${KEY_ALIAS:+--ks-key-alias "$KEY_ALIAS"} --out "$OUT/tunebench.apk" "$OUT/aligned.apk"
else
    "$BT/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
        --key-pass pass:android --out "$OUT/tunebench.apk" "$OUT/aligned.apk"
fi
rm -f "$OUT/tunebench.apk.idsig" "$OUT/base.apk" "$OUT/aligned.apk"
rm -rf "$OUT/compiled"

LISTING=$(unzip -l "$OUT/tunebench.apk")
grep -q "lib/$ABI/libtunebench.so" <<<"$LISTING" || { echo "APK has no native library" >&2; exit 1; }
[ "$(grep -c ' lib/' <<<"$LISTING")" = 1 ] || { echo "APK has native libraries for other ABIs" >&2; exit 1; }
BADGING=$("$BT/aapt2" dump badging "$OUT/tunebench.apk")
grep -q "application-icon-[0-9]*:'res/" <<<"$BADGING" || { echo "APK has no launcher icon" >&2; exit 1; }
if [ -n "${RELEASE:-}" ]; then
    ! grep -q 'application-debuggable' <<<"$BADGING" || { echo "release APK is debuggable" >&2; exit 1; }
else
    cp "$OUT/tunebench.apk" "$OUT/tunebench-debug.apk"
    SHA=$(sha256sum "$OUT/tunebench-debug.apk" | cut -d' ' -f1)
    SIZE=$(stat -c %s "$OUT/tunebench-debug.apk")
    cat > "$OUT/tunebench-debug.json" <<JSON
{"package":"$PACKAGE","version":"$VERSION","versionCode":$CODE,"abi":"$ABI","sha256":"$SHA","size":$SIZE,"resolver":"playback-off"}
JSON
fi
echo "built $OUT/tunebench.apk"
