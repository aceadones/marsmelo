import java.io.File

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// One version for every MarsMelo app: the workspace version in ../Cargo.toml (0.1.7 -> code 107).
val mmVersion: String = Regex("""(?m)^version\s*=\s*"([0-9.]+)"""")
    .find(rootProject.file("../Cargo.toml").readText())?.groupValues?.get(1) ?: "0.0.0"
val mmCode: Int = mmVersion.split(".").map { it.toInt() }.let { (a, b, c) -> a * 10000 + b * 100 + c }

// A release key comes from the environment (CI secrets); without one, release builds use the debug key.
val ksPath: String? = System.getenv("MM_KEYSTORE")?.takeIf { File(it).exists() }

android {
    namespace = "com.marsmelo"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.marsmelo.app"
        minSdk = 26
        targetSdk = 36
        versionCode = mmCode
        versionName = mmVersion
    }

    signingConfigs {
        if (ksPath != null) {
            create("release") {
                storeFile = File(ksPath)
                storePassword = System.getenv("MM_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("MM_KEY_ALIAS")
                keyPassword = System.getenv("MM_KEY_PASSWORD")
            }
        }
    }

    // play: remote mode and phone shortcuts, nothing that drives other apps (Google Play's rules).
    // full: everything in play plus this-phone mode through an Accessibility service (GitHub APK).
    flavorDimensions += "dist"
    productFlavors {
        create("play") {
            dimension = "dist"
            applicationId = "com.marsmelo.app"
            buildConfigField("boolean", "PHONE_AGENT", "false")
        }
        create("full") {
            dimension = "dist"
            applicationId = "com.marsmelo.full"
            buildConfigField("boolean", "PHONE_AGENT", "true")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = if (ksPath != null) signingConfigs.getByName("release") else signingConfigs.getByName("debug")
        }
        debug {
            applicationIdSuffix = ".debug"
        }
    }

    buildFeatures { buildConfig = true }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("generated/remoteAssets"))

    testOptions { unitTests.isReturnDefaultValues = true }
}

kotlin { jvmToolchain(17) }

// Remote mode shows the relay's own phone page, copied in at build time so there is one copy of it.
val copyRemoteAssets by tasks.registering(Sync::class) {
    from(rootProject.file("../crates/mm-relay/web")) {
        include("index.html", "phone.js", "phone.css", "mmcrypto.js", "icon-192.png", "icon.svg")
    }
    into(layout.buildDirectory.dir("generated/remoteAssets/remote"))
}
tasks.named("preBuild") { dependsOn(copyRemoteAssets) }

dependencies {
    implementation("androidx.webkit:webkit:1.12.1")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")
    implementation("com.google.android.gms:play-services-code-scanner:16.1.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}
