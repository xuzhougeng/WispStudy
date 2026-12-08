# Releasing the Android app

The Android app is given out as an APK on the project's GitHub release, beside the desktop's packages, not through a store: many of its users are in mainland China on phones without Google Play. One release of Wisp Study is one version of everything: the APK's version is the desktop's (`Cargo.toml`), and its `versionCode` is `major × 1 000 000 + minor × 1 000 + patch`.

## The key

A release APK is signed with the project's own key, made once and kept outside the repository forever: a phone takes an update only when it is signed with the same key as the APK it has. Losing the key means every user uninstalls and installs again; keep it where the desktop's signing secrets are kept.

```sh
keytool -genkeypair -v -keystore wisp-study-android.jks -alias wisp-study -keyalg RSA -keysize 4096 -validity 36500
```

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
$ANDROID_HOME/build-tools/36.1.0/apksigner verify --print-certs app/build/outputs/apk/release/WispStudy-<version>.apk
```

The certificate's SHA-256 is the same on every release; publish it once on the download page so a careful person can check the file they got.

## In the release job

The workflow is not changed by this app's first pull request; what the release job needs, for whoever adds it:

- a step on `ubuntu-latest` (or macOS) with Temurin 17 and the Android SDK (`android-actions/setup-android`), platform 36 and build tools 36.1.0;
- the keystore as a base64 secret written to a file, and the three passwords and the alias as secrets in the environment variables above;
- `./gradlew :remote:test assembleRelease` in `android/`, then `apksigner verify`;
- `WispStudy-<version>.apk` uploaded to the release with the other assets; a pull request touching `android/` builds `assembleDebug` and runs the tests, without the key.

## What the download page says

The APK is installed from outside a store, which Android asks about once. What the page should say, in the project's words:

- 下载 `WispStudy-<version>.apk`，在手机上打开它。第一次装时，手机会问是否允许浏览器（或文件管理器）安装应用：允许即可，装完可以再关掉。
- 应用不需要 Google 服务，国内的手机都能装。它只用网络和相机（扫配对二维码）两项权限，不收集任何信息。
- 更新：应用每天最多看一次 GitHub 上最新的发布，有新版本会提示并打开这个页面；它不会自己下载或安装。新版本要用同一个方式装，覆盖旧的，配对和缓存都留着。
- Some phones (Xiaomi, Huawei, OPPO, vivo) show a warning of their own for an app from outside their store; the app is safe to install, and the certificate's fingerprint is given on the page for checking.
