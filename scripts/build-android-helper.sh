#!/bin/sh
# Builds the phone-side helper (android/helper) into a dex jar that PhoneBridge
# embeds and pushes to the phone over adb.
#
# Needs a JDK (17 or newer) and the Android SDK's platform + build-tools.
# Set JAVA_HOME / ANDROID_HOME to override the locations searched below.
set -eu

ROOT=$(cd "$(dirname "$0")/.." && pwd)
SOURCES="$ROOT/android/helper/src"
STUBS="$ROOT/android/helper/stubs"
OUT="$ROOT/android/helper/build"
# Kept next to the sources (and in git) so the Mac app builds without a JDK.
JAR="$ROOT/android/helper/phonebridge-helper.jar"
MIN_API=31

fail() {
  echo "build-android-helper: $*" >&2
  exit 1
}

newest() {
  # Prints the highest-versioned entry in a directory, e.g. android-36 or 36.0.0.
  ls "$1" 2>/dev/null | sort -V | tail -n 1
}

find_sdk() {
  for candidate in "${ANDROID_HOME:-}" "${ANDROID_SDK_ROOT:-}" "$HOME/Library/Android/sdk" \
    /opt/homebrew/share/android-commandlinetools /usr/local/share/android-commandlinetools; do
    if [ -n "$candidate" ] && [ -d "$candidate/platforms" ] && [ -d "$candidate/build-tools" ]; then
      echo "$candidate"
      return
    fi
  done
}

find_java_home() {
  for candidate in "${JAVA_HOME:-}" "$(/usr/libexec/java_home 2>/dev/null || true)" \
    /opt/homebrew/opt/openjdk@17 /opt/homebrew/opt/openjdk /usr/local/opt/openjdk@17 /usr/local/opt/openjdk; do
    if [ -n "$candidate" ] && [ -x "$candidate/bin/javac" ]; then
      echo "$candidate"
      return
    fi
  done
}

SDK=$(find_sdk)
[ -n "$SDK" ] || fail "no Android SDK found. Install it (e.g. brew install --cask android-commandlinetools, then sdkmanager \"platforms;android-36\" \"build-tools;36.0.0\") or set ANDROID_HOME."
PLATFORM=$(newest "$SDK/platforms")
BUILD_TOOLS=$(newest "$SDK/build-tools")
ANDROID_JAR="$SDK/platforms/$PLATFORM/android.jar"
D8="$SDK/build-tools/$BUILD_TOOLS/d8"
[ -f "$ANDROID_JAR" ] || fail "missing $ANDROID_JAR"
[ -x "$D8" ] || fail "missing $D8"

JAVA_HOME=$(find_java_home)
[ -n "$JAVA_HOME" ] || fail "no JDK found. Install one (e.g. brew install openjdk@17) or set JAVA_HOME."
export JAVA_HOME

rm -rf "$OUT/classes" "$OUT/stubs"
mkdir -p "$OUT/classes" "$OUT/stubs"
# Stand-ins for system APIs the public SDK leaves out: compiled against, never packaged.
"$JAVA_HOME/bin/javac" -nowarn --release 11 -cp "$ANDROID_JAR" -d "$OUT/stubs" $(find "$STUBS" -name '*.java')
"$JAVA_HOME/bin/javac" -nowarn --release 11 -cp "$ANDROID_JAR:$OUT/stubs" -d "$OUT/classes" "$SOURCES"/dev/abin/phonebridge/*.java
"$D8" --min-api "$MIN_API" --lib "$ANDROID_JAR" --classpath "$OUT/stubs" --output "$JAR" "$OUT"/classes/dev/abin/phonebridge/*.class
rm -rf "$OUT/classes" "$OUT/stubs"
echo "Built $JAR (Android $PLATFORM, build-tools $BUILD_TOOLS)"
