#!/bin/sh
# Builds the development app bundle, target/dev-bundle/CodeHUD Dev.app: both binaries, the
# Info.plist with its usage text taken from design/content/strings.en.json (D070), signed with a
# stable identity so macOS remembers its permissions across rebuilds (M0.7). The identity is the
# first "Apple Development" one in the keychain, or CODEHUD_SIGN_IDENTITY ("-" signs ad hoc).
# Start it by its path, never by bundle id: open "target/dev-bundle/CodeHUD Dev.app".
#
# Usage: sh app/macos/dev-bundle.sh [--release]

set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
profile=debug
build_flag=
case "${1:-}" in
    "") ;;
    --release) profile=release; build_flag=--release ;;
    *) echo "usage: $0 [--release]" >&2; exit 2 ;;
esac

strings="$root/design/content/strings.en.json"
bundle="$root/target/dev-bundle/CodeHUD Dev.app"
contents="$bundle/Contents"

string_for() {
    value=$(awk -v key="\"$1\":" '$1 == key { sub(/^[^:]*: *"/, ""); sub(/",? *$/, ""); print; exit }' "$strings")
    case "$value" in
        "") echo "no string $1 in $strings" >&2; exit 1 ;;
        *\\*) echo "string $1 has a JSON escape, which this script does not read" >&2; exit 1 ;;
    esac
    printf '%s' "$value"
}

replace() {
    cp "$1" "$2.new"
    mv -f "$2.new" "$2"
}

microphone=$(string_for bundle.microphoneUsage)
automation=$(string_for bundle.automationUsage)

cargo build --locked -p codehud -p codehud-hook $build_flag

mkdir -p "$contents/MacOS"
replace "$root/target/$profile/codehud" "$contents/MacOS/codehud"
replace "$root/target/$profile/codehud-hook" "$contents/MacOS/codehud-hook"

version=$("$contents/MacOS/codehud" --version | awk '{ print $2 }')
cp "$root/app/macos/Info.plist" "$contents/Info.plist.new"
plutil -replace CFBundleShortVersionString -string "$version" "$contents/Info.plist.new"
plutil -replace CFBundleVersion -string "$version" "$contents/Info.plist.new"
plutil -replace NSMicrophoneUsageDescription -string "$microphone" "$contents/Info.plist.new"
plutil -replace NSAppleEventsUsageDescription -string "$automation" "$contents/Info.plist.new"
plutil -lint "$contents/Info.plist.new" >/dev/null
mv -f "$contents/Info.plist.new" "$contents/Info.plist"

identity=${CODEHUD_SIGN_IDENTITY:-}
if [ -z "$identity" ]; then
    identity=$(security find-identity -v -p codesigning | awk '/"Apple Development: / { print $2; exit }')
fi
if [ -z "$identity" ]; then
    echo "no Apple Development identity found; set CODEHUD_SIGN_IDENTITY (\"-\" signs ad hoc)" >&2
    exit 1
fi

codesign --force --timestamp=none --sign "$identity" "$contents/MacOS/codehud-hook"
codesign --force --timestamp=none --sign "$identity" "$bundle"
codesign --verify --strict "$bundle"

echo "built $bundle ($profile, version $version)"
codesign -d -r- "$bundle" 2>&1 | sed -n 's/^designated => /designated requirement: /p'
