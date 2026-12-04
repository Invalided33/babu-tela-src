plugins {
    id("com.android.application")
}

// The version comes from the workspace's Cargo.toml (`cargo xtask android`
// passes it), like the Windows installer's, and with it the build: the
// APKs published for one version (`cargo xtask android --publicar`) are
// numbered, so each is newer than the last for Android and for the app's
// own updates (crates/app/src/android/update.rs reads the same rule).
val babuVersion = (project.findProperty("babuVersion") as String?) ?: "0.0.1"
val babuBuild = ((project.findProperty("babuBuild") as String?) ?: "0").toInt()
val babuCode = babuVersion.split(".").map { it.toInt() }
    .let { (a, b, c) -> (a * 10000 + b * 100 + c) * 1000 + babuBuild }
// The key every APK is signed with: an update must have the one the
// installed app has, or Android refuses it.
val babuKeystore = project.findProperty("babuKeystore") as String?

android {
    namespace = "com.babutela.app"
    compileSdk = 36
    signingConfigs {
        if (babuKeystore != null) {
            create("babu") {
                storeFile = file(babuKeystore)
                storePassword = project.findProperty("babuKeystorePass") as String?
                keyAlias = project.findProperty("babuKeyAlias") as String?
                keyPassword = project.findProperty("babuKeystorePass") as String?
            }
        }
    }
    // Where the NDK the Rust library was built with lives (for the
    // C++ runtime GameActivity's native side needs, none here).
    defaultConfig {
        applicationId = "com.babutela.app"
        minSdk = 26
        targetSdk = 36
        versionCode = babuCode
        versionName = "$babuVersion+$babuBuild"
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            // `cargo xtask android` passes ~/.babutela/android.keystore;
            // without it, the SDK's debug key.
            signingConfig = signingConfigs.findByName("babu") ?: signingConfigs.getByName("debug")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging {
        // The library goes compressed in the APK (a third of its size to
        // download) and Android unpacks it once, when installing.
        jniLibs.useLegacyPackaging = true
    }
}

dependencies {
    // The activity android-activity's "game-activity" backend talks to
    // (its README asks for 4.4.x).
    implementation("androidx.games:games-activity:4.4.2")
    // FileProvider (androidx.core) comes with it.
    implementation("androidx.appcompat:appcompat:1.7.1")
    // Push notifications with the app closed (PushService). Its settings come
    // from build/google-services.json (`cargo xtask android` writes them to
    // res/values/firebase.xml); without them Firebase stays off.
    implementation("com.google.firebase:firebase-messaging:26.0.2")
}
