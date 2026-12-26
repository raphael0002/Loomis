plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "com.loomis.mobile.app"
    compileSdk {
        version = release(libs.versions.compileSdk.get().toInt()) { minorApiLevel = libs.versions.compileSdkMinor.get().toInt() }
    }

    defaultConfig {
        applicationId = "com.loomis.mobile"
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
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
