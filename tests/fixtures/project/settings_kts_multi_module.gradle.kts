pluginManagement {
    repositories {
        maven { url = uri("https://maven.example.com/releases") }
        google()
    }
}

includeBuild("build-logic")

rootProject.name = "MultiModuleKts"
include(
    ":app",
    ":core:ui",
    ":samples:demo",
)

// Custom directory with File(rootDir, ...)
project(":samples:demo").projectDir = File(rootDir, "./custom/demo-app")
