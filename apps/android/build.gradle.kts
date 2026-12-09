plugins {
    // Android Gradle Plugin 9 compiles Kotlin itself, with the Kotlin version below.
    id("com.android.application") version "9.5.3" apply false
    // The Compose compiler plugin must be the same version as that Kotlin.
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10" apply false
    // Only applied by :app when app/google-services.json exists (push).
    id("com.google.gms.google-services") version "4.6.0" apply false
}
