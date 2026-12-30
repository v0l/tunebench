plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

fun workspaceVersion(): String =
    rootProject.file("../../Cargo.toml").readLines()
        .first { it.trimStart().startsWith("version = ") }
        .substringAfter('"').substringBefore('"')

fun lockedVersion(crate: String): String =
    rootProject.file("../../Cargo.lock").readLines()
        .dropWhile { it != "name = \"$crate\"" }
        .first { it.startsWith("version = ") }
        .substringAfter('"').substringBefore('"')

fun versionCodeOf(version: String): Int {
    val (major, minor, patch) = version.substringBefore('-').split('.').map { it.toInt() }
    return major * 1_000_000 + minor * 10_000 + patch * 100
}

android {
    namespace = "io.v0l.tunebench"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.v0l.tunebench"
        minSdk = 26
        targetSdk = 34
        val version = System.getenv("VERSION_NAME") ?: workspaceVersion()
        versionName = version
        versionCode = System.getenv("VERSION_CODE")?.toInt() ?: versionCodeOf(version)
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }
    }

    signingConfigs {
        create("release") {
            val keystore = System.getenv("KEYSTORE_FILE")
            if (!keystore.isNullOrEmpty()) {
                storeFile = file(keystore)
                storePassword = System.getenv("KEYSTORE_PASSWORD")
                keyAlias = System.getenv("KEY_ALIAS")
                keyPassword = System.getenv("KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            if (!System.getenv("KEYSTORE_FILE").isNullOrEmpty()) {
                signingConfig = signingConfigs.getByName("release")
            }
            isMinifyEnabled = false
            isShrinkResources = false
        }
        debug {
            isDebuggable = true
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }

    kotlinOptions {
        jvmTarget = "1.8"
    }

    sourceSets {
        getByName("main") {
            jniLibs.srcDirs("src/main/jniLibs")
            res.srcDirs("../res")
        }
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

dependencies {
    implementation(project(":lumina-video-bridge"))
    implementation("org.rustls:rustls-platform-verifier:${lockedVersion("rustls-platform-verifier-android")}")
    implementation("androidx.media3:media3-exoplayer:1.2.1")
    implementation("androidx.media3:media3-exoplayer-hls:1.2.1")
    implementation("androidx.media3:media3-common:1.2.1")
    implementation("androidx.games:games-activity:4.0.0")
    implementation("androidx.appcompat:appcompat:1.6.1")
    implementation("androidx.core:core-ktx:1.12.0")
    implementation("androidx.lifecycle:lifecycle-common:2.7.0")
}
