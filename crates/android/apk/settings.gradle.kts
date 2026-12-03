// The APK around the Rust app: `cargo xtask android` builds libbabutela.so
// (crates/android) into app/src/main/jniLibs and then runs this.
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
rootProject.name = "BabuTela"
include(":app")
