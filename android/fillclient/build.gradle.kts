// A stand-in for "another app" in the tests of :fill. Never shipped, and :app does not use it.
plugins {
    alias(libs.plugins.android.application)
}

android {
    namespace = "app.keepasszero.fillclient"
    compileSdk = 36
    defaultConfig {
        applicationId = "app.keepasszero.fillclient"
        minSdk = 28
        targetSdk = 36
        versionCode = 1
        versionName = "1"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

androidComponents {
    beforeVariants(selector().withBuildType("release")) { it.enable = false }
}

dependencies {
    implementation(libs.credentials)
    implementation(libs.coroutines)
}
