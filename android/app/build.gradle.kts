import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

// The owner's app ID and signing key stay in the untracked local.properties.
val local = Properties().apply {
    rootProject.file("local.properties").takeIf { it.exists() }?.inputStream()?.use { load(it) }
}

android {
    namespace = "app.keepasszero"
    compileSdk = 36
    defaultConfig {
        applicationId = local.getProperty("kpz.applicationId") ?: "org.example.keepasszero"
        minSdk = 28
        targetSdk = 36
        versionCode = 3
        versionName = "1.0.0-beta.3"
        // JNA brings more; without our core for them the app must not install there.
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64") }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    val key = local.getProperty("kpz.storeFile")?.let {
        signingConfigs.create("owner") {
            storeFile = rootProject.file(it)
            storePassword = local.getProperty("kpz.storePassword")
            keyAlias = local.getProperty("kpz.keyAlias")
            keyPassword = local.getProperty("kpz.keyPassword")
        }
    }
    buildTypes {
        release {
            signingConfig = key
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }
    // Two apps from the same code (D38). Both can be installed at once.
    flavorDimensions += "network"
    productFlavors {
        create("online") {
            isDefault = true
            // From the owner's registrations with the services. One without it is not offered.
            buildConfigField("String", "ONEDRIVE_CLIENT_ID", "\"${local.getProperty("kpz.oneDriveClientId").orEmpty()}\"")
            buildConfigField("String", "DROPBOX_APP_KEY", "\"${local.getProperty("kpz.dropboxAppKey").orEmpty()}\"")
            buildConfigField("String", "GOOGLE_CLIENT_ID", "\"${local.getProperty("kpz.googleClientId").orEmpty()}\"")
        }
        // Without the cloud module, so without network code and the INTERNET permission.
        create("offline") { applicationIdSuffix = ".offline" }
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    // The synthetic databases every platform tests with.
    sourceSets.getByName("androidTest").assets.directories.add("../../tests/fixtures")
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // No description of our dependencies, encrypted for Google, inside the package.
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
}

/** Puts the repository's third-party notices into the app, where their licences ask for them. */
abstract class PackNotices : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val notices: RegularFileProperty

    @get:OutputDirectory
    abstract val assets: DirectoryProperty

    @TaskAction
    fun pack() {
        notices.get().asFile.copyTo(assets.file("notices.md").get().asFile, overwrite = true)
    }
}

val packNotices = tasks.register<PackNotices>("packNotices") {
    notices.set(rootProject.file("../THIRD-PARTY-NOTICES.md"))
}

androidComponents.onVariants { it.sources.assets?.addGeneratedSourceDirectory(packNotices, PackNotices::assets) }

dependencies {
    implementation(project(":core"))
    "onlineImplementation"(project(":cloud"))
    implementation(project(":fill"))
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.material3)
    implementation(libs.compose.tooling.preview)
    debugImplementation(libs.compose.tooling)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.compose)
    implementation(libs.lifecycle.viewmodel)
    implementation(libs.lifecycle.process)
    implementation(libs.core.ktx)
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.test.runner)
    androidTestImplementation(libs.uiautomator)
}
