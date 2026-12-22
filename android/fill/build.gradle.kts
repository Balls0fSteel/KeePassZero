plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "app.keepasszero.fill"
    compileSdk = 36
    defaultConfig {
        minSdk = 28
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    buildFeatures { compose = true }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // The synthetic databases every platform tests with.
    sourceSets { getByName("androidTest").assets.directories.add("../../tests/fixtures") }
}

dependencies {
    api(project(":core"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.compose)
    implementation(libs.lifecycle.viewmodel)
    implementation(libs.core.ktx)
    implementation(libs.credentials)
    implementation(libs.autofill)
    implementation(libs.camera.camera2)
    implementation(libs.camera.lifecycle)
    implementation(libs.camera.view)
    implementation(libs.zxing)
    testImplementation(libs.junit)
    // Android's own org.json as a plain library: the SDK jar only has stubs of it.
    testImplementation(libs.android.json)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.test.runner)
    androidTestImplementation(libs.uiautomator)
}

// The tests sign in from another app, as sites and apps do.
tasks.matching { it.name == "connectedDebugAndroidTest" }.configureEach { dependsOn(":fillclient:installDebug") }
