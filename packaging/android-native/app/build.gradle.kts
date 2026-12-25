// Native (egui) PdfCraft. The Rust library is built by
// build-native.sh into app/src/main/jniLibs/<abi>/libpdfcraft_android.so.
plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "ai.storyteller.pdfcraft.nativeapp"
    compileSdk = 35
    ndkVersion = "27.2.12479018"

    defaultConfig {
        applicationId = "ai.storyteller.pdfcraft.native"
        minSdk = 29
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }

    // A fixed signing key keeps test builds installable over each other (no uninstall between builds). Set
    // CRAFT_KEYSTORE (a path), CRAFT_KEYSTORE_PASSWORD and, if they differ, CRAFT_KEY_ALIAS and CRAFT_KEY_PASSWORD.
    // Without them Gradle signs with its own debug key, which differs on every machine.
    val craftKeystore = System.getenv("CRAFT_KEYSTORE")
    if (craftKeystore != null) {
        signingConfigs {
            create("craft") {
                storeFile = file(craftKeystore)
                storePassword = System.getenv("CRAFT_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("CRAFT_KEY_ALIAS") ?: "craft"
                keyPassword = System.getenv("CRAFT_KEY_PASSWORD") ?: System.getenv("CRAFT_KEYSTORE_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            signingConfigs.findByName("craft")?.let { signingConfig = it }
        }
        release {
            isMinifyEnabled = false
        }
    }

    // The Rust library is large (~140 MB, mostly the PDF engine and its embedded data). Store it
    // compressed in the APK (about 60 MB) and let Android extract it at install.
    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
}

dependencies {
    implementation("androidx.games:games-activity:4.0.0")
    implementation("androidx.appcompat:appcompat:1.7.0")
}

// games-activity pulls in kotlin-stdlib-jdk7/jdk8 1.6.21 beside stdlib 1.8.22; the duplicates break the build.
configurations.all {
    exclude(group = "org.jetbrains.kotlin", module = "kotlin-stdlib-jdk7")
    exclude(group = "org.jetbrains.kotlin", module = "kotlin-stdlib-jdk8")
}
