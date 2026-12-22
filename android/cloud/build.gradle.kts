plugins {
    alias(libs.plugins.android.library)
}

// The only module with network code and the INTERNET permission (D35). An app without it is offline.
android {
    namespace = "app.keepasszero.cloud"
    compileSdk = 36
    defaultConfig {
        minSdk = 28
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    sourceSets {
        // The simulated OneDrive serves the quick tests here and the ones on a device.
        getByName("test").kotlin.directories.add("src/sharedTest/kotlin")
        getByName("androidTest").kotlin.directories.add("src/sharedTest/kotlin")
        getByName("androidTest").assets.directories.add("../../tests/fixtures")
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(project(":core"))
    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
    testImplementation(libs.android.json)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.test.runner)
}
