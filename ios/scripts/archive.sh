#!/bin/bash
# The iPhone app archived as Release and exported for App Store Connect (TestFlight), the owner's steps in
# ios/TESTFLIGHT.md.
#
#   ios/scripts/archive.sh <build> [--upload]   archive, sign for the team in $WISP_IOS_TEAM, export the .ipa;
#                                               with --upload, send it to App Store Connect after saying what
#   ios/scripts/archive.sh <build> --unsigned   archive only, with no signing and no team: a check that Release
#                                               builds for a device, the way CI or a pull request can run it
#
# <build> is the build number (CFBundleVersion): App Store Connect takes each one once for a version, so give a
# number higher than the last upload's. The version a tester sees is MARKETING_VERSION in ios/project.yml.
# What is written goes to ios/build/release/<version>-<build>/.
#
# The signed path needs Xcode signed in (Xcode › Settings › Accounts) with an Apple ID of the team. With
# -allowProvisioningUpdates, Xcode makes what signing still lacks in that team: an Apple Distribution certificate,
# an App Store profile for com.wisp.study.ios. It creates no app record: that is made in App Store Connect first.
set -euo pipefail

ios="$(cd "$(dirname "$0")/.." && pwd)"
build=""
upload=0
unsigned=0
while [ $# -gt 0 ]; do
  case "$1" in
    --upload) upload=1; shift ;;
    --unsigned) unsigned=1; shift ;;
    -h|--help) awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "$0"; exit 0 ;;
    -*) echo "unknown option $1 (see --help)" >&2; exit 2 ;;
    *) [ -z "$build" ] || { echo "one build number only, got $build and $1" >&2; exit 2; }; build="$1"; shift ;;
  esac
done

[ -n "$build" ] || { echo "Give the build number: scripts/archive.sh <build> [--upload]. It must be higher than the last one uploaded for this version." >&2; exit 2; }
[[ "$build" =~ ^[0-9]+(\.[0-9]+){0,2}$ ]] || { echo "The build number is one to three whole numbers joined by dots (12, or 12.1), not \"$build\"." >&2; exit 2; }
[ $upload = 0 ] || [ $unsigned = 0 ] || { echo "--upload and --unsigned do not go together: an unsigned archive cannot be uploaded." >&2; exit 2; }

team="${WISP_IOS_TEAM:-}"
if [ $unsigned = 0 ] && [ -z "$team" ]; then
  echo "WISP_IOS_TEAM is not set. It is the ten-character Team ID of the Apple Developer team that publishes the app" >&2
  echo "(developer.apple.com › Account › Membership details). Set it and run again; nothing was built." >&2
  echo "To check the Release build without a team, run: scripts/archive.sh $build --unsigned" >&2
  exit 1
fi
[ $unsigned = 1 ] || [[ "$team" =~ ^[A-Z0-9]{10}$ ]] || { echo "WISP_IOS_TEAM is \"$team\", not a Team ID (ten capital letters and digits)." >&2; exit 1; }

command -v xcodegen >/dev/null || { echo "xcodegen is needed to make the Xcode project: brew install xcodegen" >&2; exit 1; }
version="$(sed -n 's/^ *MARKETING_VERSION: *"\{0,1\}\([^"]*\)"\{0,1\} *$/\1/p' "$ios/project.yml" | head -1)"
[ -n "$version" ] || { echo "no MARKETING_VERSION in $ios/project.yml" >&2; exit 1; }
bundle="com.wisp.study.ios"
out="$ios/build/release/$version-$build"
archive="$out/WispStudy.xcarchive"
rm -rf "$out"
mkdir -p "$out"

cd "$ios"
xcodegen generate -q
common=(-project WispStudy.xcodeproj -scheme WispStudy -configuration Release -destination 'generic/platform=iOS'
        -derivedDataPath "$ios/build/release/derived" -archivePath "$archive" "CURRENT_PROJECT_VERSION=$build")

if [ $unsigned = 1 ]; then
  echo "› archiving Wisp Study $version ($build), Release, unsigned" >&2
  xcodebuild archive "${common[@]}" CODE_SIGNING_ALLOWED=NO -quiet
  echo "› done, not signed and not exported: $archive" >&2
  exit 0
fi

echo "› archiving Wisp Study $version ($build), Release, signed for team $team" >&2
xcodebuild archive "${common[@]}" "DEVELOPMENT_TEAM=$team" CODE_SIGN_STYLE=Automatic -allowProvisioningUpdates -quiet

# manageAppVersionAndBuildNumber is off so that the build sent is the build given here, not one Xcode picks.
options="$out/ExportOptions.plist"
cat >"$options" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>method</key><string>app-store-connect</string>
	<key>destination</key><string>export</string>
	<key>teamID</key><string>$team</string>
	<key>signingStyle</key><string>automatic</string>
	<key>uploadSymbols</key><true/>
	<key>manageAppVersionAndBuildNumber</key><false/>
</dict>
</plist>
PLIST

echo "› exporting for App Store Connect" >&2
xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out" -exportOptionsPlist "$options" -allowProvisioningUpdates -quiet
ipa="$(find "$out" -maxdepth 1 -name '*.ipa' -print -quit)"
[ -n "$ipa" ] || { echo "the export wrote no .ipa in $out" >&2; exit 1; }
echo "› exported: $ipa" >&2

if [ $upload = 0 ]; then
  echo "› not uploaded. To send this build to TestFlight, run: scripts/archive.sh $build --upload" >&2
  exit 0
fi

echo >&2
echo "About to upload to App Store Connect (Apple's servers, for TestFlight):" >&2
echo "  Wisp Study $version, build $build, bundle $bundle, team $team" >&2
echo "  $ipa ($(du -h "$ipa" | cut -f1 | tr -d ' '))" >&2
echo "It goes to the app record of $bundle in that team, and the build number $build is then taken for $version." >&2
if [ -t 0 ]; then
  read -r -p "Upload it? Type yes to go on: " answer
  [ "$answer" = "yes" ] || { echo "Not uploaded." >&2; exit 1; }
fi

sed -i '' 's|<key>destination</key><string>export</string>|<key>destination</key><string>upload</string>|' "$options"
echo "› uploading" >&2
xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out/uploaded" -exportOptionsPlist "$options" -allowProvisioningUpdates -quiet
echo "› uploaded. App Store Connect processes it for some minutes before it shows under TestFlight." >&2
