// The Android app of Wisp Study (docs/dev/mobile.md, "The Android app"): `remote` is the protocol with
// no Android in it, tested on the JVM; `app` is the screens.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}
rootProject.name = "WispStudy"
include(":remote", ":app")
