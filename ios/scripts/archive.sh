#!/bin/bash
# The iPhone app archived as Release and exported for App Store Connect (TestFlight), the owner's steps in
# ios/TESTFLIGHT.md.
#
#   ios/scripts/archive.sh <build> [--upload]   archive, sign for the team in $WISP_IOS_TEAM, export the .ipa;
#                                               with --upload, send it to App Store Connect after saying what
#   ios/scripts/archive.sh <build> --unsigned   archive only, with no signing and no team: a check that Release
#                                               builds for a device, the way CI or a pull request can run it
#   --skip-tests                                with either: archive without running the unit tests first
#
# Before archiving, the unit tests (WispStudyTests: the protocol against crates/core/data/remote_vectors.json, the
# relays, the demo's library) run on the newest iPhone simulator, in the app's own language (zh-Hans, the one its
# people see, whatever the simulator's is), and nothing is archived when one fails. CI does not run
# them: this is where they are run, before every upload. The UI test is not run here (it takes minutes); Xcode's
# Product › Test runs it with the rest.
#
# <build> is the build number (CFBundleVersion): App Store Connect takes each one once for a version, so give a
# number higher than the last upload's. The version a tester sees is MARKETING_VERSION in ios/project.yml.
# What is written goes to ios/build/release/<version>-<build>/: the archive, export/ (the .ipa), options/ (the
# export options it wrote, apart from those xcodebuild writes beside an export) and logs/ (each step's output).
#
# The signed path needs Xcode signed in (Xcode › Settings › Accounts) with an Apple ID of the team. With
# -allowProvisioningUpdates, Xcode makes what signing still lacks in that team: an Apple Distribution certificate,
# an App Store profile for com.wisp.study.ios. It creates no app record: that is made in App Store Connect first.
set -euo pipefail

ios="$(cd "$(dirname "$0")/.." && pwd)"
build=""
upload=0
unsigned=0
tests=1
while [ $# -gt 0 ]; do
  case "$1" in
    --upload) upload=1; shift ;;
    --unsigned) unsigned=1; shift ;;
    --skip-tests) tests=0; shift ;;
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

if [ $tests = 1 ]; then
  # The newest iOS this Xcode has a simulator of, a plain "iPhone NN" on it if there is one.
  simulator="$(xcrun simctl list devices available -j | python3 -c '
import json, re, sys
found = []
for runtime, devices in json.load(sys.stdin)["devices"].items():
    m = re.search(r"iOS-(\d+)-(\d+)", runtime)
    for d in devices if m else []:
        if d["name"].startswith("iPhone"):
            found.append(((int(m[1]), int(m[2])), bool(re.fullmatch(r"iPhone \d+", d["name"])), d["name"], d["udid"]))
if found:
    version, _, name, udid = max(found)
    print(f"{udid}\t{name}, iOS {version[0]}.{version[1]}")
')"
  [ -n "$simulator" ] || { echo "No iPhone simulator to run the unit tests on (Xcode › Settings › Components). To archive without them: --skip-tests" >&2; exit 1; }
  echo "› unit tests (WispStudyTests) on ${simulator#*$'\t'}" >&2
  if ! xcodebuild test -project WispStudy.xcodeproj -scheme WispStudy -only-testing:WispStudyTests \
       -destination "platform=iOS Simulator,id=${simulator%%$'\t'*}" -testLanguage zh-Hans -testRegion CN \
       -derivedDataPath "$ios/build/test" -resultBundlePath "$out/tests.xcresult" -quiet; then
    echo >&2
    echo "The unit tests failed: nothing was archived. What failed: open $out/tests.xcresult in Xcode, or" >&2
    echo "  xcrun xcresulttool get test-results summary --path $out/tests.xcresult" >&2
    echo "To archive anyway: scripts/archive.sh $build --skip-tests" >&2
    exit 1
  fi
  echo "› unit tests passed" >&2
fi
common=(-project WispStudy.xcodeproj -scheme WispStudy -configuration Release -destination 'generic/platform=iOS'
        -derivedDataPath "$ios/build/release/derived" -archivePath "$archive" "CURRENT_PROJECT_VERSION=$build")

if [ $unsigned = 1 ]; then
  echo "› archiving Wisp Study $version ($build), Release, unsigned" >&2
  xcodebuild archive "${common[@]}" CODE_SIGNING_ALLOWED=NO -quiet
  echo "› done, not signed and not exported: $archive" >&2
  exit 0
fi

# Every xcodebuild of the signed path writes its whole output to a log under $out/logs as well as the screen, so
# that a failure can be told apart: Apple's services out of reach (seen: error -1005 from
# developerservices2.apple.com in the middle of an export) is not a missing certificate or profile, and running
# again later is then all there is to do.
logs="$out/logs"
mkdir -p "$logs"
explain() {
  local log="$1" what="$2"
  echo >&2
  if grep -Eqi -- 'NSURLErrorDomain|(error|Code=) ?-10(0[0-9]|1[0-9]|20)([^0-9]|$)|network connection was lost|Internet connection appears to be offline|request timed out|could not connect to the server|hostname could not be found|developerservices2\.apple\.com.*(fail|error|unreach)' "$log"; then
    echo "$what failed because Apple's services could not be reached (a network error, not the signing set-up)." >&2
    echo "Nothing is wrong with the team, certificate or profile as far as this run can tell: run the same command again" >&2
    echo "once the network is back. The lines it failed on:" >&2
  elif grep -Eqi -- 'No profiles for|provisioning profile|No signing certificate|No Accounts|not signed in|No account for team|Signing for .* requires a development team' "$log"; then
    echo "$what failed on signing: a certificate, a profile or the Xcode account is missing (TESTFLIGHT.md, steps 1 to 4)." >&2
    echo "The lines it failed on:" >&2
  else
    echo "$what failed. The lines it failed on:" >&2
  fi
  grep -Ei -- 'error|fail' "$log" | tail -8 | sed 's/^/  /' >&2
  echo "The whole output: $log" >&2
}
# run <log name> <what, for a sentence> <command…>: the command's output on the screen and in the log; its status.
run() {
  local log="$logs/$1.log" what="$2"; shift 2
  set +e
  "$@" 2>&1 | tee "$log"
  local status=${PIPESTATUS[0]}
  set -e
  [ "$status" = 0 ] || { explain "$log" "$what"; exit 1; }
}

echo "› archiving Wisp Study $version ($build), Release, signed for team $team" >&2
run archive "The archive" xcodebuild archive "${common[@]}" "DEVELOPMENT_TEAM=$team" CODE_SIGN_STYLE=Automatic -allowProvisioningUpdates -quiet

# The options are written here, in a folder of their own: an export writes its own ExportOptions.plist into its
# export path, laid out differently, and must not be able to stand in for these. The upload's are written anew
# from the same text and their destination set by PlistBuddy, which fails if the key is not there, then read back.
# manageAppVersionAndBuildNumber is off so that the build sent is the build given here, not one Xcode picks.
options="$out/options"
mkdir -p "$options"
write_options() {
  cat >"$1" <<PLIST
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
}
destination_of() { /usr/libexec/PlistBuddy -c "Print :destination" "$1"; }
write_options "$options/export.plist"
[ "$(destination_of "$options/export.plist")" = export ] || { echo "the export options in $options/export.plist do not say export" >&2; exit 1; }

echo "› exporting for App Store Connect" >&2
run export "The export" xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out/export" -exportOptionsPlist "$options/export.plist" -allowProvisioningUpdates -quiet
ipa="$(find "$out/export" -maxdepth 1 -name '*.ipa' -print -quit)"
[ -n "$ipa" ] || { echo "the export wrote no .ipa in $out/export" >&2; exit 1; }
echo "› exported: $ipa" >&2

if [ $upload = 0 ]; then
  echo "› not uploaded. To send this build to TestFlight, run: scripts/archive.sh $build --upload" >&2
  exit 0
fi

write_options "$options/upload.plist"
/usr/libexec/PlistBuddy -c "Set :destination upload" "$options/upload.plist" >/dev/null
[ "$(destination_of "$options/upload.plist")" = upload ] || { echo "the upload options in $options/upload.plist do not say upload; nothing was sent" >&2; exit 1; }

echo >&2
echo "About to upload to App Store Connect (Apple's servers, for TestFlight):" >&2
echo "  Wisp Study $version, build $build, bundle $bundle, team $team" >&2
echo "  $ipa ($(du -h "$ipa" | cut -f1 | tr -d ' '))" >&2
echo "It goes to the app record of $bundle in that team, and the build number $build is then taken for $version." >&2
if [ -t 0 ]; then
  read -r -p "Upload it? Type yes to go on: " answer
  [ "$answer" = "yes" ] || { echo "Not uploaded." >&2; exit 1; }
fi

# Not -quiet: the upload's own words are the only proof it went. An export that ends well without them sent nothing.
echo "› uploading" >&2
run upload "The upload" xcodebuild -exportArchive -archivePath "$archive" -exportPath "$out/upload" -exportOptionsPlist "$options/upload.plist" -allowProvisioningUpdates
grep -q 'Upload succeeded' "$logs/upload.log" || { echo >&2; echo "xcodebuild ended without saying \"Upload succeeded\": take it that nothing was uploaded. The whole output: $logs/upload.log" >&2; exit 1; }
echo "› uploaded: xcodebuild said \"Upload succeeded\". App Store Connect processes it for some minutes before it shows under TestFlight." >&2
