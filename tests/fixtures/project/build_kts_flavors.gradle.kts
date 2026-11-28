plugins {
    alias(libs.plugins.androidApplication)
}

android {
    namespace = "com.example.kts"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.example.kts.app"
        minSdk = 24
        targetSdk = 36
    }

    flavorDimensions += listOf("tier", "env")

    productFlavors {
        create("free") {
            dimension = "tier"
            applicationIdSuffix = ".free"
        }
        create("pro") {
            dimension = "tier"
            applicationId = "com.example.kts.pro"
        }
        create("staging") {
            dimension = "env"
            applicationIdSuffix = ".staging"
        }
        create("prod") {
            dimension = "env"
        }
    }

    buildTypes {
        getByName("debug") {
            applicationIdSuffix = ".debug"
            // Nested block must not confuse sibling buildType detection
            matchingFallbacks += listOf("debug")
            proguardFiles(getDefaultProguardFile("proguard-android.txt"))
        }
        named("release") {
            isMinifyEnabled = true
        }
        create("qa") {
            applicationIdSuffix = ".qa"
        }
    }
}
