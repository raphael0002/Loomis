import groovy.json.JsonSlurper

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

/** The workspace's version, so that the phone app always has the desktop's. */
val shipped: String = Regex("""(?m)^version = "(\d+\.\d+\.\d+)"""")
    .find(providers.fileContents(layout.projectDirectory.file("../../Cargo.toml")).asText.get())!!
    .groupValues[1]
val keystore: String? = providers.environmentVariable("LOOMIS_KEYSTORE").orNull

android {
    namespace = "com.loomis.mobile.app"
    compileSdk {
        version = release(libs.versions.compileSdk.get().toInt()) { minorApiLevel = libs.versions.compileSdkMinor.get().toInt() }
    }

    defaultConfig {
        applicationId = "com.loomis.mobile"
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        versionCode = shipped.split(".").fold(0) { code, part -> code * 100 + part.toInt() }
        versionName = shipped
        // Libraries bring files for more processors than the Rust core is built for.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        firebase()?.forEach { (name, value) -> resValue("string", name, value) }
    }

    buildFeatures {
        resValues = true
    }

    // Without a key the release build stays unsigned.
    if (keystore != null) {
        signingConfigs.create("release") {
            storeFile = file(keystore)
            storePassword = providers.environmentVariable("LOOMIS_KEYSTORE_PASSWORD").get()
            keyAlias = providers.environmentVariable("LOOMIS_KEY_ALIAS").get()
            keyPassword = storePassword
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.findByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "keep-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(project(":shared"))
    implementation(libs.activity.compose)
    implementation(libs.compose.foundation)
    implementation(libs.firebase.messaging)
    implementation(libs.credentials)
    implementation(libs.credentials.play)
    implementation(libs.googleid)
    constraints {
        implementation(libs.fragment) {
            because("Firebase brings one from before permission questions worked with it")
        }
    }
}

/**
 * What Google's own plugin reads from the file a Firebase project gives for this app, under the names
 * the library looks for. Without the file the app builds and works, only without notifications.
 */
fun firebase(): Map<String, String>? {
    val file = providers.fileContents(layout.projectDirectory.file("google-services.json")).asText.orNull ?: return null
    val root = JsonSlurper().parseText(file) as Map<*, *>
    val project = root["project_info"] as Map<*, *>
    val client = (root["client"] as List<*>).filterIsInstance<Map<*, *>>().single {
        val info = (it["client_info"] as Map<*, *>)["android_client_info"] as Map<*, *>
        info["package_name"] == "com.loomis.mobile"
    }
    return mapOf(
        "google_app_id" to (client["client_info"] as Map<*, *>)["mobilesdk_app_id"],
        "google_api_key" to ((client["api_key"] as List<*>).first() as Map<*, *>)["current_key"],
        "gcm_defaultSenderId" to project["project_number"],
        "project_id" to project["project_id"],
    ).mapValues { it.value as String }
}

tasks.register<Exec>("core") {
    group = "build"
    description = "Rebuilds libloomis.so from crates/mobile for phones and the emulator."
    val root = rootDir.parentFile
    val sdk = providers.environmentVariable("ANDROID_HOME").orElse("").get()
    workingDir = root
    environment("ANDROID_NDK_HOME", "$sdk/ndk/${libs.versions.ndk.get()}")
    environment("SQLX_OFFLINE", "true")
    environment("CARGO_TARGET_DIR", root.resolve("target/android").path)
    commandLine(
        "cargo", "ndk", "-t", "arm64-v8a", "-t", "x86_64", "-P", libs.versions.minSdk.get(),
        "-o", projectDir.resolve("src/main/jniLibs").path, "build", "-p", "mobile", "--release",
    )
}
