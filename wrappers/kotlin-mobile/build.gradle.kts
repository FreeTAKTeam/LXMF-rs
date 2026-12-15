import com.android.build.api.variant.KotlinMultiplatformAndroidComponentsExtension

plugins {
    kotlin("multiplatform") version "2.4.20"
    id("com.android.kotlin.multiplatform.library") version "9.2.1"
    `maven-publish`
}

group = "org.freetakteam.lxmf"
version = file("../../VERSION").readText().trim().removePrefix("v")

val workspace = file("../..")
val targetDir = providers.environmentVariable("CARGO_TARGET_DIR")
    .map { file(it) }.getOrElse(workspace.resolve("target"))
val releaseHost = providers.gradleProperty("releaseHost").map(String::toBoolean).getOrElse(false)
val hostProfile = if (releaseHost) "release" else "debug"
val hostLibrary = targetDir.resolve("$hostProfile/${System.mapLibraryName("lxmf_kotlin")}")
val generated = layout.buildDirectory.dir("generated/uniffi")
val cargoHost = tasks.register<Exec>("cargoHost") {
    // Cargo tracks all path dependencies and build scripts.
    commandLine("cargo", "build", "--locked", "-p", "lxmf-kotlin")
    if (releaseHost) args("--release")
}
val bindings = tasks.register<Exec>("bindings") {
    dependsOn(cargoHost)
    inputs.files(hostLibrary, "uniffi.toml")
    outputs.dir(generated)
    val generator = providers.environmentVariable("GOBLEY_BINDGEN").getOrElse("gobley-uniffi-bindgen")
    commandLine(generator, "--library", hostLibrary,
        "--config", "uniffi.toml", "--out-dir", generated.get().asFile)
}

val jnaVersion = "5.17.0"
kotlin {
    jvmToolchain(21)
    jvm()
    android {
        namespace = "org.freetakteam.lxmf.easy"
        compileSdk = 37
        minSdk = 24
    }
    mapOf(
        iosArm64() to "aarch64-apple-ios",
        iosSimulatorArm64() to "aarch64-apple-ios-sim",
    ).forEach { (target, triple) ->
        val rust = tasks.register<Exec>("cargo${target.name.replaceFirstChar(Char::uppercase)}") {
            commandLine("cargo", "build", "--locked", "-p", "lxmf-kotlin", "--release", "--target", triple)
        }
        val interop = target.compilations.getByName("main").cinterops.create("lxmf_kotlin") {
            definitionFile.set(file("src/nativeInterop/cinterop/lxmf_kotlin.def"))
            includeDirs(generated.get().dir("nativeInterop/cinterop/headers/lxmf_kotlin"))
            extraOpts("-libraryPath", targetDir.resolve("$triple/release").path)
        }
        tasks.named(interop.interopProcessingTaskName) { dependsOn(rust, bindings) }
    }

    sourceSets {
        commonMain.dependencies {
            api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.11.0")
            implementation("org.jetbrains.kotlinx:atomicfu:0.29.0")
            implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.11.0")
        }
        jvmMain.dependencies { implementation("net.java.dev.jna:jna:$jnaVersion") }
        androidMain.dependencies {
            implementation("net.java.dev.jna:jna:$jnaVersion@aar")
            implementation("androidx.annotation:annotation:1.9.1")
        }
        configureEach {
            val sourceSet = name
            if (sourceSet in listOf("commonMain", "jvmMain", "androidMain", "nativeMain"))
                kotlin.srcDir(files(generated.map { it.dir("$sourceSet/kotlin") }).builtBy(bindings))
        }
        commonTest.dependencies {
            implementation(kotlin("test"))
            implementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.11.0")
        }
        jvmTest.get().kotlin.srcDir(workspace.resolve("examples/sdk-easy/kotlin-mobile"))
        jvmTest.dependencies {
            implementation(kotlin("test-junit5"))
            runtimeOnly("org.junit.platform:junit-platform-launcher:1.13.4")
        }
    }
}

// JNA selects the library for the current host by resource prefix.
val hostOs = when {
    System.getProperty("os.name").startsWith("Windows") -> "win32"
    System.getProperty("os.name").startsWith("Mac") -> "darwin"
    else -> "linux"
}
val hostArch = when (val arch = System.getProperty("os.arch")) {
    "amd64", "x86_64" -> "x86-64"
    "arm64" -> "aarch64"
    else -> arch
}
tasks.named<Jar>("jvmJar") {
    dependsOn(cargoHost)
    from(hostLibrary) { into("$hostOs-$hostArch") }
}
tasks.withType<Test>().configureEach {
    dependsOn(cargoHost)
    systemProperty("jna.library.path", hostLibrary.parent)
    inputs.files(providers.environmentVariable("RETICULUMD_BIN").map { listOf(it) }.orElse(emptyList()))
    useJUnitPlatform()
}

abstract class AndroidRust : Exec() {
    @get:OutputDirectory abstract val output: DirectoryProperty
}
val androidRust = tasks.register<AndroidRust>("cargoAndroid") {
    output.set(layout.buildDirectory.dir("generated/androidJni"))
    // Let Cargo invalidate native outputs for changes anywhere in its dependency graph.
    outputs.upToDateWhen { false }
    commandLine("cargo", "ndk", "-t", "arm64-v8a", "-t", "x86_64", "--platform", "24",
        "-o", output.get().asFile, "build", "--release", "--locked", "-p", "lxmf-kotlin")
}
extensions.configure<KotlinMultiplatformAndroidComponentsExtension> {
    onVariants { variant ->
        // AGP inspects Kotlin source roots before compilation for profiles and annotations.
        variant.lifecycleTasks.registerPreBuild(bindings)
        variant.sources.jniLibs?.addGeneratedSourceDirectory(androidRust, AndroidRust::output)
    }
}
// Keep the original wrapper entry point for CI and downstream builds.
tasks.register("test") { dependsOn("jvmTest") }
