import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.remdesk.agent"
    compileSdk = 36
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "com.remdesk.agent"
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            abiFilters += "arm64-v8a"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

// Compila o núcleo em Rust para o Android antes de montar o app.
// A biblioteca gerada vai para app/src/main/jniLibs, que o git ignora.
val cargoNdk by tasks.registering(Exec::class) {
    workingDir = rootProject.projectDir.parentFile
    if (System.getenv("ANDROID_NDK_HOME").isNullOrBlank()) {
        environment(
            "ANDROID_NDK_HOME",
            android.sdkDirectory.resolve("ndk/${android.ndkVersion}").absolutePath,
        )
    }
    commandLine(
        "cargo", "ndk", "-t", "arm64-v8a", "-o", "android/app/src/main/jniLibs",
        "build", "--release", "-p", "remdesk-agent-jni",
    )
}

tasks.named("preBuild") {
    dependsOn(cargoNdk)
}
