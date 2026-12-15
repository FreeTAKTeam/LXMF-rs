plugins {
    kotlin("multiplatform") version "2.4.20"
    id("com.android.kotlin.multiplatform.library") version "9.2.1"
    `maven-publish`
}

group = "org.freetakteam.lxmf"
version = file("../../VERSION").readText().trim().removePrefix("v")

kotlin {
    jvmToolchain(21)
    jvm()
    android {
        namespace = "org.freetakteam.lxmf.easy"
        compileSdk = 37
        minSdk = 24
    }
    iosArm64()
    iosSimulatorArm64()

    sourceSets {
        commonMain.dependencies {
            api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.11.0")
        }
        commonTest.dependencies {
            implementation(kotlin("test"))
            implementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.11.0")
        }
        jvmTest.dependencies {
            implementation(kotlin("test-junit5"))
            runtimeOnly("org.junit.platform:junit-platform-launcher:1.13.4")
        }
    }
}

tasks.withType<Test>().configureEach { useJUnitPlatform() }

// Keep the original wrapper entry point for CI and downstream builds.
tasks.register("test") { dependsOn("jvmTest") }
