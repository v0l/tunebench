pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "tunebench"
include(":app")
include(":lumina-video-bridge")
project(":lumina-video-bridge").projectDir =
    file(System.getenv("LUMINA_BRIDGE_DIR") ?: "../lumina-video-bridge")
