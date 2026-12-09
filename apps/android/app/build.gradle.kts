plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

// Push is optional. Without a Firebase project file the app builds and works when opened
// by hand; with it, the Firebase code under src/push replaces the empty one under src/nopush.
val push = file("google-services.json").exists()
if (push) apply(plugin = "com.google.gms.google-services")
val pushSources = if (push) "src/push" else "src/nopush"

android {
    namespace = "dev.farloop.android"
    compileSdk = 37

    defaultConfig {
        applicationId = "dev.farloop.android"
        minSdk = 29
        targetSdk = 37
        versionCode = 1
        versionName = "0.1"
        // The engine is built for these two only.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildFeatures { compose = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets.getByName("main").kotlin.directories += "$pushSources/java"

    // The release key comes from outside, so that it is never in the repository:
    // FARLOOP_ANDROID_KEYSTORE (a file), FARLOOP_ANDROID_KEYSTORE_PASSWORD,
    // FARLOOP_ANDROID_KEY_ALIAS and FARLOOP_ANDROID_KEY_PASSWORD. Without them the release
    // build comes out unsigned, which no phone installs. See release.sh.
    val releaseKeystore: String? = System.getenv("FARLOOP_ANDROID_KEYSTORE")
    if (releaseKeystore != null) {
        signingConfigs.create("release") {
            storeFile = file(releaseKeystore)
            storePassword = System.getenv("FARLOOP_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = System.getenv("FARLOOP_ANDROID_KEY_ALIAS")
            keyPassword = System.getenv("FARLOOP_ANDROID_KEY_PASSWORD")
        }
    }

    buildTypes.getByName("release") {
        // Not minified: the generated engine API is reached through JNA by name, and keep
        // rules for it have not been written.
        isMinifyEnabled = false
        signingConfig = signingConfigs.findByName("release")
    }
}

androidComponents {
    onVariants { variant ->
        // The push source set brings the manifest entry for its messaging service.
        if (push) variant.sources.manifests.addStaticManifestFile("src/push/AndroidManifest.xml")
    }
}

dependencies {
    // The newest Compose that compiles against API 37.0; 2026.11 asks for 37.1.
    //noinspection GradleDependency
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.1")
    // Auth Tab and Custom Tabs: the system auth browser.
    implementation("androidx.browser:browser:1.10.0")
    // The relay link.
    implementation("com.squareup.okhttp3:okhttp:5.5.1")
    // The generated engine API calls the Rust library through JNA.
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    // The pairing code scanner, all inside the app: CameraX for the preview and the
    // frames, ZXing to read the QR code. No Play services at run time, and it works offline.
    implementation("androidx.camera:camera-camera2:1.7.0")
    implementation("androidx.camera:camera-lifecycle:1.7.0")
    implementation("androidx.camera:camera-view:1.7.0")
    implementation("com.google.zxing:core:3.5.4")
    // The launch screen, the same on Android 10 and 11 as on 12 and later.
    implementation("androidx.core:core-splashscreen:1.2.0")
    if (push) {
        implementation("com.google.firebase:firebase-messaging:26.0.2")
        // Play services still asks for a 2018 version of this library, which the activity
        // result API (the Auth Tab's result, the permissions) cannot work with.
        implementation("androidx.fragment:fragment:1.9.1")
    }
    testImplementation("junit:junit:4.13.2")
}
