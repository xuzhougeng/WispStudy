import java.util.Properties
import javax.imageio.ImageIO

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

/** The repository around `android/`: the app takes what it shares with the desktop and the iPhone app from there. */
val repository: File = rootProject.projectDir.parentFile

/**
 * The app's own version, apart from the desktop's: a release of it is the tag `android-v<this>`, which
 * `.github/workflows/android-release.yml` holds against this line (RELEASE.md, "A release, step by step").
 */
val wispVersion = "0.8.0"
val wispVersionCode: Int = wispVersion.split('.').map(String::toInt).let { (a, b, c) -> a * 1_000_000 + b * 1_000 + c }

/**
 * The release key: from `android/signing.properties` (never in the repository) or the environment, as RELEASE.md
 * says. Without it a release build is made unsigned and the debug build is signed with the debug key as always.
 */
val signing = Properties().apply {
    rootProject.file("signing.properties").takeIf { it.isFile }?.inputStream()?.use(::load)
}
fun signingValue(name: String, variable: String): String? = signing.getProperty(name) ?: System.getenv(variable)
val releaseStore = signingValue("storeFile", "WISP_ANDROID_KEYSTORE")
val releaseStorePassword = signingValue("storePassword", "WISP_ANDROID_KEYSTORE_PASSWORD")
val releaseKeyAlias = signingValue("keyAlias", "WISP_ANDROID_KEY_ALIAS")
val releaseKeyPassword = signingValue("keyPassword", "WISP_ANDROID_KEY_PASSWORD")
val canSignRelease = listOf(releaseStore, releaseStorePassword, releaseKeyAlias, releaseKeyPassword).all { !it.isNullOrBlank() }

android {
    namespace = "com.wisp.study.android"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.wisp.study.android"
        minSdk = 28
        targetSdk = 36
        versionCode = wispVersionCode
        versionName = wispVersion
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        if (canSignRelease) {
            create("release") {
                storeFile = file(releaseStore!!)
                storePassword = releaseStorePassword
                keyAlias = releaseKeyAlias
                keyPassword = releaseKeyPassword
                enableV2Signing = true
                enableV3Signing = true
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = if (canSignRelease) signingConfigs.getByName("release") else null
        }
        debug {
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        resources.excludes += setOf("META-INF/AL2.0", "META-INF/LGPL2.1", "META-INF/*.kotlin_module", "DebugProbesKt.bin")
    }

    dependenciesInfo {
        // No signing block of Google's in the APK: it is given out as a file, not through a store.
        includeInApk = false
        includeInBundle = false
    }

    lint {
        abortOnError = true
        // The text of the app is Chinese first; English is a translation, not a missing default.
        disable += setOf("MissingTranslation")
    }
}

kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

/**
 * The files the app shares with the iPhone app and the desktop, taken where they are at build time and never
 * copied into `android/`: the page an answer is drawn in (`ios/WispStudy/Web`), the demo's fixtures
 * (`ios/Demo/fixtures`), and the icon (`assets/branding/app-icon.png`). Once both apps are merged these move to a
 * folder of their own (docs/dev/mobile.md, "The Android app").
 */
abstract class SharedAssets : DefaultTask() {
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE) abstract val web: DirectoryProperty
    @get:InputDirectory @get:PathSensitive(PathSensitivity.RELATIVE) abstract val demo: DirectoryProperty
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @TaskAction
    fun take() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        web.get().asFile.copyRecursively(out.resolve("web"))
        demo.get().asFile.copyRecursively(out.resolve("demo"))
    }
}

/** The icon: the mark of `assets/branding/app-icon.png` as it is (the welcome screen) and its square cut to the edges (the adaptive icon's foreground). */
abstract class SharedIcon : DefaultTask() {
    @get:InputFile @get:PathSensitive(PathSensitivity.RELATIVE) abstract val icon: RegularFileProperty
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    @TaskAction
    fun take() {
        val out = outputDir.get().asFile
        out.deleteRecursively()
        val source = icon.get().asFile
        out.resolve("drawable-nodpi").mkdirs()
        source.copyTo(out.resolve("drawable-nodpi/wisp_mark.png"))
        // The rounded square of the mark runs from 32 to 480 of 512: cut to it, the launcher's mask gives the corners.
        val image = ImageIO.read(source)
        val inset = image.width * 32 / 512
        val square = image.getSubimage(inset, inset, image.width - 2 * inset, image.height - 2 * inset)
        out.resolve("mipmap-xxxhdpi").mkdirs()
        ImageIO.write(square, "png", out.resolve("mipmap-xxxhdpi/ic_launcher_art.png"))
    }
}

val sharedAssets = tasks.register<SharedAssets>("sharedAssets") {
    web.set(repository.resolve("ios/WispStudy/Web"))
    demo.set(repository.resolve("ios/Demo/fixtures"))
    outputDir.set(layout.buildDirectory.dir("generated/shared/assets"))
}
val sharedIcon = tasks.register<SharedIcon>("sharedIcon") {
    icon.set(repository.resolve("assets/branding/app-icon.png"))
    outputDir.set(layout.buildDirectory.dir("generated/shared/res"))
}

androidComponents {
    onVariants { variant ->
        variant.sources.assets?.addGeneratedSourceDirectory(sharedAssets, SharedAssets::outputDir)
        variant.sources.res?.addGeneratedSourceDirectory(sharedIcon, SharedIcon::outputDir)
    }
}

// The APK under the name the download page gives it: WispStudy-<version>.apk.
@Suppress("DEPRECATION")
android.applicationVariants.all {
    val variant = this
    outputs.all {
        (this as com.android.build.gradle.internal.api.BaseVariantOutputImpl).outputFileName =
            if (variant.buildType.name == "release") "WispStudy-$wispVersion.apk" else "WispStudy-$wispVersion-${variant.buildType.name}.apk"
    }
}

dependencies {
    implementation(project(":remote"))
    implementation(libs.pdfbox)
    implementation(libs.coroutines.android)
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.icons)
    implementation(libs.activity.compose)
    implementation(libs.core.ktx)
    implementation(libs.lifecycle.compose)
    implementation(libs.webkit)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.zxing.core)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.session)
    implementation(libs.work.runtime)
    implementation(libs.window)
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.ext)
    androidTestImplementation(libs.junit)
}
