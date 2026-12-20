import java.io.File
import org.apache.tools.ant.taskdefs.condition.Os
import org.gradle.api.DefaultTask
import org.gradle.api.GradleException
import org.gradle.api.logging.LogLevel
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.TaskAction
import javax.inject.Inject
import org.gradle.process.ExecOperations
import org.gradle.process.ProcessExecutionException

abstract class BuildTask : DefaultTask() {
    @get:Inject
    abstract val execOperations: ExecOperations

    @Input
    var rootDirRel: String? = null
    @Input
    var projectDir: String? = null
    @Input
    var target: String? = null
    @Input
    var release: Boolean? = null

    @TaskAction
    fun assemble() {
        val executable = """bun"""
        try {
            runTauriCli(executable)
        } catch (e: Exception) {
            if (isNonZeroExit(e)) {
                throw e
            }
            if (Os.isFamily(Os.FAMILY_WINDOWS)) {
                // Try different Windows-specific extensions only when launching failed
                val fallbacks = listOf(
                    "$executable.exe",
                    "$executable.cmd",
                    "$executable.bat",
                )

                var lastException: Exception = e
                for (fallback in fallbacks) {
                    try {
                        runTauriCli(fallback)
                        return
                    } catch (fallbackException: Exception) {
                        if (isNonZeroExit(fallbackException)) {
                            throw fallbackException
                        }
                        lastException = fallbackException
                    }
                }
                throw lastException
            } else {
                throw e
            }
        }
    }

    private fun isNonZeroExit(e: Throwable): Boolean {
        var cur: Throwable? = e
        while (cur != null) {
            if (cur is ProcessExecutionException) {
                return true
            }
            cur = cur.cause
        }
        return false
    }

    fun runTauriCli(executable: String) {
        val rootDirRel = rootDirRel ?: throw GradleException("rootDirRel cannot be null")
        val target = target ?: throw GradleException("target cannot be null")
        val release = release ?: throw GradleException("release cannot be null")
        val tauriDir = File(projectDir, rootDirRel).canonicalFile
        val repoRoot = tauriDir.parentFile ?: tauriDir
        val args = listOf("tauri", "android", "android-studio-script")

        execOperations.exec {
            workingDir(tauriDir)
            configureAndroidBuildEnv(environment, tauriDir, repoRoot)
            executable(executable)
            args(args)
            if (logger.isEnabled(LogLevel.DEBUG)) {
                args("-vv")
            } else if (logger.isEnabled(LogLevel.INFO)) {
                args("-v")
            }
            if (release) {
                args("--release")
            }
            args(listOf("--target", target))
        }.assertNormalExitValue()
    }

    private data class TargetSpec(
        val triple: String,
        val clangTriple: String,
        val cmakeToolchainRel: String,
    )

    private fun configureAndroidBuildEnv(
        env: MutableMap<String, Any>,
        tauriDir: File,
        repoRoot: File,
    ) {
        val isWindows = Os.isFamily(Os.FAMILY_WINDOWS)

        if (envString(env, "ARCHHIVE_KEEP_SCCACHE_ANDROID").isNullOrEmpty()) {
            env["RUSTC_WRAPPER"] = ""
            env["CARGO_BUILD_RUSTC_WRAPPER"] = ""
        }

        if (envString(env, "CARGO_BUILD_JOBS").isNullOrEmpty()) {
            env["CARGO_BUILD_JOBS"] = "4"
        }

        val apiLevel = resolveApiLevel(env, tauriDir)
        val sdkRoot = resolveSdkRoot(env)
        val ndkHome = resolveNdkHome(env, sdkRoot) ?: return

        val hostTag = when {
            isWindows -> "windows-x86_64"
            Os.isFamily(Os.FAMILY_MAC) -> "darwin-x86_64"
            else -> "linux-x86_64"
        }
        val ndkBin = File(ndkHome, "toolchains/llvm/prebuilt/$hostTag/bin")
        val arFile = File(ndkBin, if (isWindows) "llvm-ar.exe" else "llvm-ar")
        val clangFallback = File(ndkBin, if (isWindows) "clang.exe" else "clang")
        if (!ndkBin.isDirectory || !arFile.isFile || !clangFallback.isFile) {
            return
        }

        env["ANDROID_NDK_HOME"] = ndkHome.absolutePath
        env["ANDROID_NDK_ROOT"] = ndkHome.absolutePath
        env["ANDROID_API_LEVEL"] = apiLevel

        val cmakeExe = if (isWindows) resolveNonMsysCmake(env, sdkRoot) else null

        val targets = listOf(
            TargetSpec("aarch64-linux-android", "aarch64-linux-android", "scripts/cmake/android.toolchain.cmake"),
            TargetSpec("armv7-linux-androideabi", "armv7a-linux-androideabi", "scripts/cmake/armeabi-v7a/android.toolchain.cmake"),
            TargetSpec("i686-linux-android", "i686-linux-android", "scripts/cmake/x86/android.toolchain.cmake"),
            TargetSpec("x86_64-linux-android", "x86_64-linux-android", "scripts/cmake/x86_64/android.toolchain.cmake"),
        )

        val ext = if (isWindows) ".cmd" else ""
        for (spec in targets) {
            val ccFile = File(ndkBin, "${spec.clangTriple}${apiLevel}-clang$ext").takeIf { it.isFile } ?: clangFallback
            val cxxFile = File(ndkBin, "${spec.clangTriple}${apiLevel}-clang++$ext").takeIf { it.isFile } ?: ccFile
            val cc = ccFile.absolutePath
            val cxx = cxxFile.absolutePath
            val ar = arFile.absolutePath
            val targetFlag = "--target=${spec.clangTriple}$apiLevel"
            val under = spec.triple.replace('-', '_')
            val upper = under.uppercase()

            env["CC_${spec.triple}"] = cc
            env["CXX_${spec.triple}"] = cxx
            env["AR_${spec.triple}"] = ar
            env["CC_$under"] = cc
            env["CXX_$under"] = cxx
            env["AR_$under"] = ar
            env["CFLAGS_${spec.triple}"] = targetFlag
            env["CFLAGS_$under"] = targetFlag
            env["CXXFLAGS_${spec.triple}"] = targetFlag
            env["CXXFLAGS_$under"] = targetFlag
            env["CARGO_TARGET_${upper}_LINKER"] = cc
            env["BINDGEN_EXTRA_CLANG_ARGS_$upper"] = targetFlag

            val toolchainFile = File(repoRoot, spec.cmakeToolchainRel)
            if (toolchainFile.isFile) {
                env["CMAKE_TOOLCHAIN_FILE_$under"] = toolchainFile.absolutePath
            }
            if (cmakeExe != null) {
                env["CMAKE_$under"] = cmakeExe.absolutePath
            }
        }

        val pathKey = env.keys.firstOrNull { it.equals("PATH", ignoreCase = true) } ?: "PATH"
        val currentPath = env[pathKey]?.toString() ?: ""
        if (!currentPath.contains(ndkBin.absolutePath, ignoreCase = isWindows)) {
            env[pathKey] = ndkBin.absolutePath + File.pathSeparator + currentPath
        }
    }

    private fun envString(env: Map<String, Any>, key: String): String? =
        env[key]?.toString()?.trim()?.takeIf { it.isNotEmpty() }
            ?: System.getenv(key)?.trim()?.takeIf { it.isNotEmpty() }

    private fun resolveApiLevel(env: Map<String, Any>, tauriDir: File): String {
        envString(env, "ANDROID_API_LEVEL")?.let { return it }
        envString(env, "ANDROID_PLATFORM")?.let { return it }
        val conf = File(tauriDir, "tauri.android.conf.json")
        if (conf.isFile) {
            val match = Regex("\"minSdkVersion\"\\s*:\\s*(\\d+)").find(conf.readText())
            if (match != null) {
                return match.groupValues[1]
            }
        }
        return "24"
    }

    private fun resolveSdkRoot(env: Map<String, Any>): File? {
        val explicit = envString(env, "ANDROID_SDK_ROOT") ?: envString(env, "ANDROID_HOME")
        if (explicit != null) {
            return File(explicit)
        }
        val localAppData = System.getenv("LOCALAPPDATA")
        if (!localAppData.isNullOrBlank()) {
            val candidate = File(localAppData, "Android/Sdk")
            if (candidate.isDirectory) return candidate
        }
        return null
    }

    private fun resolveNdkHome(env: Map<String, Any>, sdkRoot: File?): File? {
        for (key in listOf("ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "NDK_HOME")) {
            val raw = envString(env, key)
            if (raw != null) {
                val f = File(raw)
                if (f.isDirectory) return f
            }
        }
        val ndkParent = sdkRoot?.let { File(it, "ndk") } ?: return null
        if (!ndkParent.isDirectory) return null
        return ndkParent.listFiles()
            ?.filter { it.isDirectory }
            ?.maxByOrNull { it.name }
    }

    private fun resolveNonMsysCmake(env: Map<String, Any>, sdkRoot: File?): File? {
        val sdkCmakeParent = sdkRoot?.let { File(it, "cmake") }
        if (sdkCmakeParent != null && sdkCmakeParent.isDirectory) {
            val fromSdk = sdkCmakeParent.listFiles()
                ?.filter { it.isDirectory }
                ?.sortedByDescending { it.name }
                ?.map { File(it, "bin/cmake.exe") }
                ?.firstOrNull { it.isFile }
            if (fromSdk != null) return fromSdk
        }

        val pathKey = env.keys.firstOrNull { it.equals("PATH", ignoreCase = true) } ?: "PATH"
        val pathVal = env[pathKey]?.toString() ?: System.getenv("PATH") ?: ""
        for (entry in pathVal.split(File.pathSeparatorChar)) {
            val trimmed = entry.trim()
            if (trimmed.isEmpty() || trimmed.contains("msys64", ignoreCase = true)) {
                continue
            }
            val candidate = File(trimmed, "cmake.exe")
            if (candidate.isFile) {
                return candidate
            }
        }
        return null
    }
}
