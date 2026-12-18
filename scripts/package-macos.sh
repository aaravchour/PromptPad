#!/bin/sh
# Local packaging candidate: builds a universal (Apple Silicon + Intel)
# PromptPad.app and a drag-to-install DMG in dist/.
# Ad-hoc signing permits local execution; it is not a release signature.
set -eu

repo_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
candidate="$repo_dir/dist/PromptPad.app"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$repo_dir/Cargo.toml" | head -n 1)
dmg="$repo_dir/dist/PromptPad-$version-macos-universal.dmg"

command -v cargo >/dev/null || { echo "cargo is required (install Rust with rustup)." >&2; exit 1; }
command -v rustup >/dev/null || { echo "rustup is required to add the Intel and Apple Silicon targets." >&2; exit 1; }
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
export MACOSX_DEPLOYMENT_TARGET=11.0
for target in aarch64-apple-darwin x86_64-apple-darwin; do
    (cd "$repo_dir" && cargo build --release --locked --target "$target")
done
universal="$repo_dir/target/universal-apple-darwin/release"
mkdir -p "$universal"
lipo -create -output "$universal/promptpad" \
    "$repo_dir/target/aarch64-apple-darwin/release/promptpad" \
    "$repo_dir/target/x86_64-apple-darwin/release/promptpad"
binary="$universal/promptpad"
test -x "$binary" || { echo "The release build did not produce $binary." >&2; exit 1; }

# Replace only the previous candidate bundle.
if [ -d "$candidate" ]; then
    rm -r "$candidate"
fi
mkdir -p "$candidate/Contents/MacOS" "$candidate/Contents/Resources/licenses"
cp "$binary" "$candidate/Contents/MacOS/promptpad"
cp "$repo_dir/LICENSE" "$candidate/Contents/Resources/licenses/PromptPad-MIT.txt"
cp "$repo_dir/THIRD_PARTY_NOTICES.md" "$candidate/Contents/Resources/THIRD_PARTY_NOTICES.md"
cp -R "$repo_dir/licenses/fonts" "$candidate/Contents/Resources/licenses/fonts"

# App icon. Xcode 26 or later compiles the layered Icon Composer file into a
# Liquid Glass Assets.car (plus a matching .icns for older macOS). Without it,
# fall back to assets/PromptPad.icns, a static render of the same icon.
if xcrun actool "$repo_dir/assets/PromptPad.icon" --compile "$candidate/Contents/Resources" \
    --platform macosx --minimum-deployment-target 11.0 --app-icon PromptPad \
    --output-partial-info-plist "$candidate/Contents/icon-partial.plist" >/dev/null 2>&1 \
    && [ -f "$candidate/Contents/Resources/Assets.car" ]; then
    rm -f "$candidate/Contents/icon-partial.plist"
else
    echo "actool could not compile assets/PromptPad.icon (needs Xcode 26+); using the static icon." >&2
    rm -f "$candidate/Contents/icon-partial.plist"
    cp "$repo_dir/assets/PromptPad.icns" "$candidate/Contents/Resources/PromptPad.icns"
fi

cat > "$candidate/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>PromptPad</string>
    <key>CFBundleDisplayName</key><string>PromptPad</string>
    <key>CFBundleIdentifier</key><string>io.github.aaravchour.promptpad</string>
    <key>CFBundleExecutable</key><string>promptpad</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleIconFile</key><string>PromptPad</string>
    <key>CFBundleIconName</key><string>PromptPad</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
</dict>
</plist>
PLIST

codesign --force --sign - "$candidate"
codesign --verify --strict "$candidate"

# Drag-to-install disk image: the app next to a link to /Applications.
staging="$repo_dir/dist/dmg-staging"
if [ -d "$staging" ]; then
    rm -r "$staging"
fi
mkdir -p "$staging"
cp -R "$candidate" "$staging/PromptPad.app"
ln -s /Applications "$staging/Applications"
rm -f "$dmg"
hdiutil create -quiet -volname "PromptPad $version" -srcfolder "$staging" -fs HFS+ -format UDZO "$dmg"
rm -r "$staging"
hdiutil verify -quiet "$dmg"

echo "$candidate"
echo "$dmg"
