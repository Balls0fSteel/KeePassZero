pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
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

rootProject.name = "KeePassZero"
include(":core", ":cloud", ":fill", ":fillclient", ":app")

// Build output stays in the repository's ignored target folder.
val output = rootDir.resolve("../target/android").canonicalFile
gradle.beforeProject {
    layout.buildDirectory.set(output.resolve(if (path == ":") "root" else name))
}
