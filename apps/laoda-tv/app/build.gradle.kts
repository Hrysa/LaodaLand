import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins { id("com.android.application") }

val launcherTarget = providers.gradleProperty("launcherTarget").orElse("standard").get()
require(launcherTarget in setOf("standard", "xiaomi")) { "launcherTarget must be standard or xiaomi" }
val xiaomiHome = launcherTarget == "xiaomi"

android {
    testBuildType = "debug"
    buildFeatures { resValues = true }
    namespace = "com.laoda.launcher"
    compileSdk { version = release(37) { minorApiLevel = 0 } }
    buildToolsVersion = "36.0.0"
    defaultConfig {
        applicationId = if (xiaomiHome) "com.ts.launcher" else "com.laoda.launcher"
        manifestPlaceholders["homeGuardEnabled"] = (!xiaomiHome).toString()
        resValue("bool", "home_guard_available", (!xiaomiHome).toString())
        testInstrumentationRunner = providers.gradleProperty("checkRunner").orElse("com.laoda.launcher.cloud.CloudChecks").get()
        minSdk = 28
        targetSdk = 37
        versionCode = 43
        versionName = "0.10.17"
    }
    signingConfigs {
        create("localRelease") {
            storeFile = rootProject.file(".signing/launcher.p12")
            storePassword = rootProject.file(".signing/launcher.password").readText().trim()
            keyAlias = "launcher"
            keyPassword = storePassword
            enableV1Signing = true
            enableV2Signing = true
        }
    }
    buildTypes {
        debug { applicationIdSuffix = ".checks" }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            signingConfig = signingConfigs.getByName("localRelease")
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    compileOptions {
        isCoreLibraryDesugaringEnabled = true
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}
kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_17 } }

dependencies {
    implementation("org.jsoup:jsoup:1.24.1")
    coreLibraryDesugaring("com.android.tools:desugar_jdk_libs_nio:2.1.5")
    implementation("com.google.zxing:core:3.5.4")
    val media3 = "1.11.1"
    implementation("androidx.media3:media3-exoplayer:$media3")
    implementation("androidx.media3:media3-exoplayer-hls:$media3")
    implementation("androidx.media3:media3-exoplayer-dash:$media3")
    implementation("androidx.media3:media3-datasource-okhttp:$media3")
    implementation("androidx.media3:media3-ui:$media3")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
