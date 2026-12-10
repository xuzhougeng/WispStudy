# Releasing the Android app

The Android app is given out as an APK on GitHub releases of its own, not through a store: many of its users are in mainland China on phones without Google Play. A tag `android-v<version>` starts `.github/workflows/android-release.yml`, which builds it, signs it, checks the signature and publishes it as that tag's release, `https://github.com/xuzhougeng/WispStudy/releases/download/android-v<version>/WispStudy-<version>.apk`, with its sha256 in the release's `SHA256SUMS`. The desktop's releases (`v<version>`, `release.yml`) carry no APK.

The app's version is its own, apart from the desktop's: `wispVersion` in `app/build.gradle.kts` (0.1.0 for the first release). A phone app and a desktop app of different versions pair as long as they speak the protocol of the same `v`; the phone's version is only shown on the computer. Its `versionCode` is `major × 1 000 000 + minor × 1 000 + patch`, worked out from the version at build time, so it grows with every release without anyone raising it (0.1.0 is 1000). Android takes an update only with a larger `versionCode`, so a version is never released twice. Builds made before the app had a version of its own were numbered as the desktop (0.33.0, code 33000) and signed with the debug key: a phone that has one uninstalls it before the first release goes on.

An Android release is never the repository's latest release (`gh release create --latest=false`, and the workflow fails if one became it): the desktop finds its update at `releases/latest` (`wisp_net::latest_release`), and the project page's download buttons read the same. The app finds its own releases by the tag's prefix (`Update.check`, `docs/dev/mobile.md`), and the desktop window links to them by their title (`remote::ANDROID_APP`: GitHub's release search for 「Wisp Study for Android」, the title every Android release is given; no desktop release's notes may say that phrase).

## A release, step by step

1. **The version.** Raise `wispVersion` in `app/build.gradle.kts` in a pull request and merge it. Optionally, the notes in `android/release-notes/android-v<version>.md` (Chinese, as the desktop's); without them the release gets a short paragraph on how to install.
2. **The tag** on that merge commit, the version with `android-v` before it:

   ```sh
   git tag android-v<version> <commit> && git push origin android-v<version>
   ```

   The workflow checks the tag against `wispVersion` and stops on a mismatch, checks the four secrets are set, builds and tests, signs, checks the certificate (one, the release key's) and publishes the release with the APK and `SHA256SUMS`, not as the latest.
3. **Check** the release page: one APK named `WispStudy-<version>.apk`, the run's log showing apksigner's lines and the certificate `23:BB:B2:95:…:DA:D8:6A`, and `releases/latest` still the desktop's. Phones offer it within a day, and install it from inside the app (`docs/dev/mobile.md`, "The app updates itself"): the release's notes are what the card shows, its `## 安装` section left out, and an APK of another name than `WispStudy-<version>.apk` is not found.

If a run fails after the tag was pushed, fix the workflow on `main` and run it by hand: **Actions › Android release › Run workflow**, from `main`, with the tag and *publish* on (or `gh workflow run android-release.yml --ref main -f tag=android-v<version> -f publish=true`). A manual run takes the workflow from the branch it is run from and builds the tag's tree; re-running the failed run would use the tag's own copy of the workflow and fail the same way.

## The key

A release APK is signed with the project's own key, made once and kept outside the repository forever: a phone takes an update only when it is signed with the same key as the APK it has. Losing the key means every user uninstalls and installs again (losing their pairing); a key that leaks lets anyone make an APK the installed apps take as an update. The owner made it on 2026-12-08 (a PKCS12 store, alias `wisp-study`, the store's and the key's password the same); its certificate's SHA-256 begins `23:BB:B2:95` and ends `DA:D8:6A`, and the release workflow refuses an APK whose certificate is any other.

The owner's steps, once:

1. Make the key (done):
   ```sh
   keytool -genkeypair -v -storetype PKCS12 -keystore wisp-study-android.p12 -alias wisp-study -keyalg RSA -keysize 4096 -validity 36500
   ```
2. Keep a copy of the store and its password somewhere safe besides the Mac it was made on (a password manager, an encrypted backup): the repository's secrets cannot be read back, so they are not a copy.
3. Add four repository secrets (Settings › Secrets and variables › Actions):

   | Secret | |
   |---|---|
   | `ANDROID_KEYSTORE_BASE64` | the store file as base64: `base64 -i wisp-study-android.p12 \| pbcopy` |
   | `ANDROID_KEYSTORE_PASSWORD` | the store's password |
   | `ANDROID_KEY_ALIAS` | `wisp-study` |
   | `ANDROID_KEY_PASSWORD` | the key's password (here the store's) |

   With one missing, a release stops before it builds anything, as it does for the desktop's secrets.
4. Check the fingerprint the first release prints against the key's: `keytool -list -v -keystore wisp-study-android.p12 -alias wisp-study` gives it as `SHA256:`.

The build reads the key from `android/signing.properties` (ignored by git), or from the environment when that file is not there:

| `signing.properties` | Environment | |
|---|---|---|
| `storeFile` | `WISP_ANDROID_KEYSTORE` | path of the `.jks` |
| `storePassword` | `WISP_ANDROID_KEYSTORE_PASSWORD` | |
| `keyAlias` | `WISP_ANDROID_KEY_ALIAS` | `wisp-study` |
| `keyPassword` | `WISP_ANDROID_KEY_PASSWORD` | |

Without all four a release build is made unsigned (`WispStudy-<version>.apk`, which no phone installs) and the debug build is signed with the debug key as always, so a checkout without the key still builds and tests.

## Building

```sh
cd android
./gradlew :remote:test assembleRelease
# app/build/outputs/apk/release/WispStudy-<version>.apk
```

Check it before it goes out:

```sh
$ANDROID_HOME/build-tools/35.0.0/apksigner verify --print-certs app/build/outputs/apk/release/WispStudy-<version>.apk
```

The certificate's SHA-256 is the same on every release; publish it once on the download page so a careful person can check the file they got.

## In the workflows

- **A release** (a pushed tag `android-v<version>`, or a manual run of one): `android-release.yml`, on `ubuntu-latest` with Temurin 17, the runner's own SDK (its `sdkmanager` installs platform 36 and build tools 35.0.0; no action) and Gradle's cache (`gradle/actions/setup-gradle`). It writes `ANDROID_KEYSTORE_BASE64` to a file under the runner's temporary folder, passes it and the other three secrets as the `WISP_ANDROID_*` variables above, runs `./gradlew :remote:test assembleRelease`, prints the APK's package line (version and `versionCode`), verifies the signature with `apksigner verify --print-certs`, prints its whole output and the certificate's SHA-256, and stops unless one certificate signs the APK and it is the release key's (`CERT_SHA256_BEGINS`, `CERT_SHA256_ENDS` in the job). `aapt2` and `apksigner` are those of the build tools the APK is built with (`BUILD_TOOLS`, 35.0.0), never the highest the runner has: build tools 37.0.0 prints `V3.0 Signer: certificate …` where 35.0.0 prints `Signer #1 certificate …`, which failed the desktop's v0.33.0 run (when the APK was still part of it) on a rightly signed APK; the digest is read from either wording. The publish job then requires exactly `WispStudy-<version>.apk`, writes `SHA256SUMS` and creates the release with both (`--latest=false`), or uploads them again to one that exists.
- **A rehearsal** (a pull request that touches `android-release.yml` or Gradle's files: `android/**/*.kts`, `*.pro`, `android/gradle/`, `gradle.properties`): the same job without any secret, so the release APK is built unsigned; the job checks it carries no signature and keeps it as the run's artifact `android`, renamed `WispStudy-<version>-unsigned.apk` (no phone installs it). Nothing is published. Other changes under `android/` are CI's.
- **CI** (`ci.yml`, job `Android`): when the change touches the part `android` of `.github/ci/parts.py` (`android/`, what the app takes from elsewhere: `ios/WispStudy/Web/`, `ios/Demo/fixtures/`, `assets/branding/app-icon.png`, the test vectors) or the workflows, the protocol's JVM tests, `assembleDebug` and `assembleRelease` without the key (R8 included, so a change that breaks the release's build shows in the pull request). It runs on its own runner beside the desktop's three, which take longer, so it adds runner minutes and no time to a run: about 4 minutes with Gradle's cache warm, a few more on its first run (the unsigned release build alone took 1 min 23 s on a Mac with the cache warm).

## What the download page says

The APK is installed from outside a store, which Android asks about once. What the page should say, in the project's words:

- 下载 `WispStudy-<version>.apk`，在手机上打开它。第一次装时，手机会问是否允许浏览器（或文件管理器）安装应用：允许即可，装完可以再关掉。
- 应用不需要 Google 服务，国内的手机都能装。它只用网络和相机（扫配对二维码）两项权限，不收集任何信息。
- 更新：应用每天最多看一次 GitHub 上 Android 版的发布，有新版本会提示，点「更新」就在应用里下载那一版的 APK，核对过校验值和签名后交给系统安装，覆盖旧的，配对和缓存都留着。第一次更新时手机会问是否允许 Wisp Study 安装应用，允许即可。
- Some phones (Xiaomi, Huawei, OPPO, vivo) show a warning of their own for an app from outside their store; the app is safe to install, and the certificate's fingerprint is given on the page for checking.
