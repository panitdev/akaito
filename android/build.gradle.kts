plugins {
    id("com.android.application") version "9.0.1"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10"
    id("org.jetbrains.kotlin.plugin.serialization") version "2.2.10"
}

android {
    namespace = "dev.akaito"
    compileSdk { version = release(36) { minorApiLevel = 1 } }
    buildToolsVersion = "36.1.0"
    defaultConfig {
        applicationId = "dev.akaito"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "1.0"
    }
    // Without a key the release build stays unsigned.
    val keystore = System.getenv("AKAITO_ANDROID_KEYSTORE")
    if (keystore != null)
        signingConfigs.create("release") {
            storeFile = file(keystore)
            storePassword = System.getenv("AKAITO_ANDROID_KEYSTORE_PASSWORD")
            keyAlias = "akaito"
            keyPassword = storePassword
        }
    buildTypes {
        getByName("release") {
            signingConfig = signingConfigs.findByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
        create("benchmark") {
            initWith(getByName("release"))
            isDebuggable = false
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
        }
    }
    buildFeatures { compose = true }
    // The logo's strokes and timing are shared with the web and desktop apps.
    sourceSets["main"].assets.directories.add("../web/src/brand")
    if (System.getenv("AKAITO_NATIVE_URL") != null) {
        sourceSets["test"].kotlin.directories.add("src/live/java")
    }
    testOptions { unitTests.isIncludeAndroidResources = true }
}

dependencies {
    val compose = platform("androidx.compose:compose-bom:2026.02.01")
    implementation(compose)
    implementation("androidx.activity:activity-compose:1.12.4")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.animation:animation")
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.9.0")
    testImplementation(compose)
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.16.1")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

tasks.withType<Test>().configureEach {
    maxHeapSize = "1536m"
    systemProperty("user.home", gradle.gradleUserHomeDir.path)
    systemProperty("robolectric.dependency.repo.url", "https://repo.maven.apache.org/maven2")
    if (System.getenv("AKAITO_NATIVE_URL") != null) {
        outputs.upToDateWhen { false }
    }
}
