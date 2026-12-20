import java.util.Properties

plugins {
    id("com.android.application")
}

android {
    namespace = "com.fuck.compressor"
    compileSdk = 37

    defaultConfig {
        applicationId = "com.fuck.compressor"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.4.0"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging {
        jniLibs { useLegacyPackaging = true }
    }
    signingConfigs {
        create("release") {
            // Signing secrets are NOT in git: put storeFile/storePassword/keyAlias/keyPassword in
            // <project>/keystore.properties (gitignored), see README.
            val kf = rootProject.file("keystore.properties")
            if (!kf.exists()) {
                throw GradleException("缺少 keystore.properties（storeFile / storePassword / keyAlias / keyPassword），见 README「签名」一节")
            }
            val kp = Properties()
            kf.inputStream().use { kp.load(it) }
            storeFile = rootProject.file(kp.getProperty("storeFile") ?: "keystore/fuck.jks")
            storePassword = kp.getProperty("storePassword")
            keyAlias = kp.getProperty("keyAlias")
            keyPassword = kp.getProperty("keyPassword")
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("release")
        }
    }
    lint {
        checkReleaseBuilds = false
        abortOnError = false
    }
}
