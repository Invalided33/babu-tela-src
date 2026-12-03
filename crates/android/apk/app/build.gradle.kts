plugins {
    id("com.android.application")
}

// The version comes from the workspace's Cargo.toml (`cargo xtask android`
// passes it), like the Windows installer's.
val babuVersion = (project.findProperty("babuVersion") as String?) ?: "0.0.1"
val babuCode = babuVersion.split(".").map { it.toInt() }.let { (a, b, c) -> a * 10000 + b * 100 + c }

android {
    namespace = "com.babutela.app"
    compileSdk = 36
    // Where the NDK the Rust library was built with lives (for the
    // C++ runtime GameActivity's native side needs, none here).
    defaultConfig {
        applicationId = "com.babutela.app"
        minSdk = 26
        targetSdk = 36
        versionCode = babuCode
        versionName = babuVersion
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            // Signed by `cargo xtask android` with the key in
            // ~/.babutela/android.keystore (debug builds use the SDK's).
            signingConfig = signingConfigs.getByName("debug")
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
