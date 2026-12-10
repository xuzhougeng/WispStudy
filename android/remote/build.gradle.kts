// The phone's side of docs/dev/mobile.md with no Android in it: keys and sealing, the pairing link, the relay's
// requests, frames and parts, the PDF cache and the demo. Tested on the JVM against the repository's own vectors.
plugins {
    alias(libs.plugins.kotlin.jvm)
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}
kotlin { compilerOptions { jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17) } }

dependencies {
    api(libs.coroutines.core)
    api(libs.serialization.json)
    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
}

tasks.test {
    // Read where they are, never copied: a change in them is a change of the protocol.
    val repository = rootProject.projectDir.parentFile
    systemProperty("wisp.vectors", repository.resolve("crates/core/data/remote_vectors.json").path)
    systemProperty("wisp.demo", repository.resolve("ios/Demo/fixtures").path)
    systemProperty("wisp.layout", repository.resolve("crates/core/data/layout_sample.json").path)
    inputs.file(repository.resolve("crates/core/data/remote_vectors.json"))
    systemProperty("wisp.remote", repository.resolve("crates/core/src/remote.rs").path)
    inputs.file(repository.resolve("crates/core/data/layout_sample.json"))
    inputs.file(repository.resolve("crates/core/src/remote.rs"))
    inputs.dir(repository.resolve("ios/Demo/fixtures"))
}
