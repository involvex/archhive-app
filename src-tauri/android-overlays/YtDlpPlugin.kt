package com.archhive.app

import android.Manifest
import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Looper
import android.provider.MediaStore
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import kotlinx.coroutines.CoroutineExceptionHandler
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.BufferedReader
import java.io.File
import java.io.InputStreamReader
import java.util.concurrent.TimeUnit

@TauriPlugin
class YtDlpPlugin(private val activity: Activity) : Plugin(activity) {

    // Last-resort guard: an uncaught Throwable in a plugin coroutine (e.g. a
    // LinkageError from youtubedl-android) must not take the whole app down.
    private val scope = CoroutineScope(
        Dispatchers.IO + CoroutineExceptionHandler { _, e ->
            Log.e("YtDlpPlugin", "Uncaught error in plugin coroutine", e)
        }
    )
    @Volatile private var initialized = false
    @Volatile private var ffmpegPath: String? = null
    @Volatile private var ffprobePath: String? = null
    @Volatile private var ffmpegLibDir: String? = null
    /** Last init failure, surfaced in "not initialized" responses for diagnosis. */
    @Volatile private var initError: String? = null

    /**
     * Lazily initialize YoutubeDL + FFmpeg (idempotent, thread-safe).
     * FFmpeg.init unpacks Android-native shared libs from libffmpeg.zip.so into
     * app-private storage. The executables are libffmpeg.so / libffprobe.so in
     * the native library dir and must be run with LD_LIBRARY_PATH set to the
     * unpacked packages/ffmpeg/usr/lib directory.
     */
    @Synchronized
    private fun ensureInitialized(): Boolean {
        if (initialized) return true
        return try {
            YoutubeDL.getInstance().init(activity)
            try {
                FFmpeg.getInstance().init(activity)
            } catch (e: Throwable) {
                // FFmpeg module may be absent in some builds; yt-dlp can still run.
                Log.w("YtDlpPlugin", "FFmpeg.init failed (media tools may be unavailable)", e)
            }
            waitForFfmpegLibsUnpack()
            resolveMediaToolsLocked()
            initialized = true
            true
        } catch (e: Throwable) {
            Log.e("YtDlpPlugin", "Failed to init YoutubeDL", e)
            initError = "${e.javaClass.simpleName}: ${e.message ?: ""}"
            false
        }
    }

    private fun notInitialized(what: String): String {
        val cause = initError ?: return "$what not initialized"
        return "$what not initialized ($cause)"
    }

    /** FFmpeg.init is async; wait until libavdevice appears in the unpacked tree. */
    private fun waitForFfmpegLibsUnpack() {
        val libDir = File(
            activity.applicationContext.noBackupFilesDir,
            "youtubedl-android/packages/ffmpeg/usr/lib"
        )
        val marker = File(libDir, "libavdevice.so.61")
        var waited = 0
        while (waited < 60_000 && (!libDir.isDirectory || !marker.isFile)) {
            Thread.sleep(250)
            waited += 250
        }
    }

    @Synchronized
    private fun resolveMediaToolsLocked() {
        val ctx = activity.applicationContext
        val nativeDir = File(ctx.applicationInfo.nativeLibraryDir)
        val ffmpegUsrLib = File(ctx.noBackupFilesDir, "youtubedl-android/packages/ffmpeg/usr/lib")
        // libc++_shared.so (needed by librubberband.so) ships in the python package.
        val pythonUsrLib = File(ctx.noBackupFilesDir, "youtubedl-android/packages/python/usr/lib")
        val libDirs = buildList {
            if (ffmpegUsrLib.isDirectory) add(ffmpegUsrLib.absolutePath)
            if (pythonUsrLib.isDirectory) add(pythonUsrLib.absolutePath)
            if (nativeDir.isDirectory) add(nativeDir.absolutePath)
        }
        ffmpegLibDir = libDirs.takeIf { it.isNotEmpty() }?.joinToString(":")

        val pkgRoot = File(ctx.noBackupFilesDir, "youtubedl-android/packages/ffmpeg")
        // Prefer unpacked ELF binaries (correct RUNPATH) over jni stub libffmpeg.so.
        ffmpegPath = findNamedFile(pkgRoot, "ffmpeg", maxDepth = 8)?.absolutePath
        ffprobePath = findNamedFile(pkgRoot, "ffprobe", maxDepth = 8)?.absolutePath

        if (ffmpegPath == null || ffprobePath == null) {
            val ff = File(nativeDir, "libffmpeg.so")
            val fp = File(nativeDir, "libffprobe.so")
            if (ffmpegPath == null && ff.isFile && ff.length() > 1024L) {
                ffmpegPath = ff.absolutePath
            }
            if (ffprobePath == null && fp.isFile && fp.length() > 1024L) {
                ffprobePath = fp.absolutePath
            }
        }

        Log.i(
            "YtDlpPlugin",
            "media tools: ffmpeg=${ffmpegPath ?: "missing"} ffprobe=${ffprobePath ?: "missing"} libDir=${ffmpegLibDir ?: "missing"}"
        )
    }

    private fun findNamedFile(dir: File, name: String, maxDepth: Int): File? {
        if (maxDepth < 0 || !dir.isDirectory) return null
        val children = dir.listFiles() ?: return null
        for (child in children) {
            // Exact binary name only — skip directories named "ffmpeg" and lib*.so stubs.
            if (child.isFile && child.name == name && child.length() > 1024L) {
                child.setExecutable(true, false)
                return child
            }
        }
        for (child in children) {
            if (child.isDirectory) {
                findNamedFile(child, name, maxDepth - 1)?.let { return it }
            }
        }
        return null
    }

    private fun shellQuote(value: String): String =
        "'" + value.replace("'", "'\\''") + "'"

    private fun runProcess(binary: String, args: Array<String>): Triple<String, String, Int> {
        resolveMediaToolsLocked()
        val libDir = ffmpegLibDir
        val argList = args.joinToString(" ") { shellQuote(it) }
        val cmd: Array<String> = if (!libDir.isNullOrBlank()) {
            val script =
                "export LD_LIBRARY_PATH=${shellQuote(libDir)}; exec ${shellQuote(binary)} $argList"
            arrayOf("/system/bin/sh", "-c", script)
        } else {
            arrayOf(binary, *args)
        }
        val pb = ProcessBuilder(*cmd)
            .redirectErrorStream(false)
            .directory(activity.filesDir)
        val proc = pb.start()
        val stdout = StringBuilder()
        val stderr = StringBuilder()
        val outReader = Thread {
            BufferedReader(InputStreamReader(proc.inputStream)).use { r ->
                var line: String?
                while (r.readLine().also { line = it } != null) {
                    stdout.append(line).append('\n')
                }
            }
        }
        val errReader = Thread {
            BufferedReader(InputStreamReader(proc.errorStream)).use { r ->
                var line: String?
                while (r.readLine().also { line = it } != null) {
                    stderr.append(line).append('\n')
                }
            }
        }
        outReader.start()
        errReader.start()
        val finished = proc.waitFor(10, TimeUnit.MINUTES)
        outReader.join(5_000)
        errReader.join(5_000)
        val code = if (finished) proc.exitValue() else {
            proc.destroyForcibly()
            -1
        }
        return Triple(stdout.toString(), stderr.toString(), code)
    }

    /**
     * Ensure FFmpeg/ffprobe are initialized and report paths/versions.
     * Returns: { ok, ffmpegPath, ffprobePath, ffmpegVersion, ffprobeVersion, message }
     */
    @Command
    fun ensureMediaTools(invoke: Invoke) {
        scope.launch {
            val ret = JSObject()
            if (!ensureInitialized()) {
                ret.put("ok", false)
                ret.put("message", notInitialized("YoutubeDL/FFmpeg"))
                invoke.resolve(ret)
                return@launch
            }
            // Re-resolve in case init just unpacked
            withContext(Dispatchers.IO) {
                resolveMediaToolsLocked()
            }
            val ff = ffmpegPath
            val fp = ffprobePath
            ret.put("ok", ff != null && fp != null)
            ret.put("ffmpegPath", ff ?: "")
            ret.put("ffprobePath", fp ?: "")
            ret.put("message", if (ff != null && fp != null) "ok" else "ffmpeg/ffprobe binaries not found after FFmpeg.init")
            var ffmpegOk = false
            var ffprobeOk = false
            if (ff != null) {
                val (out, err, code) = withContext(Dispatchers.IO) {
                    runProcess(ff, arrayOf("-version"))
                }
                val ver = (out.ifBlank { err }).lineSequence().firstOrNull()?.trim() ?: ""
                ret.put("ffmpegVersion", ver)
                ffmpegOk = code == 0 && ver.contains("ffmpeg", ignoreCase = true)
            } else {
                ret.put("ffmpegVersion", "")
            }
            if (fp != null) {
                val (out, err, code) = withContext(Dispatchers.IO) {
                    runProcess(fp, arrayOf("-version"))
                }
                val ver = (out.ifBlank { err }).lineSequence().firstOrNull()?.trim() ?: ""
                ret.put("ffprobeVersion", ver)
                ffprobeOk = code == 0 && ver.contains("ffprobe", ignoreCase = true)
            } else {
                ret.put("ffprobeVersion", "")
            }
            ret.put("ok", ffmpegOk && ffprobeOk)
            if (!(ffmpegOk && ffprobeOk)) {
                ret.put(
                    "message",
                    "ffmpeg/ffprobe present but failed -version (check LD_LIBRARY_PATH / FFmpeg.init unpack)"
                )
            }
            invoke.resolve(ret)
        }
    }

    /**
     * Execute ffmpeg or ffprobe.
     * Args: { tool: "ffmpeg"|"ffprobe", args: string[] }
     * Returns: { stdout, stderr, exitCode }
     */
    @Command
    fun executeMedia(invoke: Invoke) {
        val payload = invoke.parseArgs(MediaArgs::class.java)
        val tool = payload.tool.trim().lowercase()
        if (tool != "ffmpeg" && tool != "ffprobe") {
            val ret = JSObject()
            ret.put("stdout", "")
            ret.put("stderr", "tool must be ffmpeg or ffprobe")
            ret.put("exitCode", -1)
            invoke.resolve(ret)
            return
        }

        scope.launch {
            if (!ensureInitialized()) {
                val ret = JSObject()
                ret.put("stdout", "")
                ret.put("stderr", notInitialized("YoutubeDL/FFmpeg"))
                ret.put("exitCode", -1)
                invoke.resolve(ret)
                return@launch
            }
            val binary = if (tool == "ffmpeg") ffmpegPath else ffprobePath
            if (binary == null) {
                val ret = JSObject()
                ret.put("stdout", "")
                ret.put("stderr", "$tool binary not found (FFmpeg.init did not unpack it)")
                ret.put("exitCode", -1)
                invoke.resolve(ret)
                return@launch
            }
            try {
                val (stdout, stderr, code) = withContext(Dispatchers.IO) {
                    runProcess(binary, payload.args)
                }
                val ret = JSObject()
                ret.put("stdout", stdout)
                ret.put("stderr", stderr)
                ret.put("exitCode", code)
                invoke.resolve(ret)
            } catch (e: Throwable) {
                val ret = JSObject()
                ret.put("stdout", "")
                ret.put("stderr", e.message ?: "Unknown error")
                ret.put("exitCode", -1)
                invoke.resolve(ret)
            }
        }
    }

    /**
     * Execute a yt-dlp command.
     * Args: { args: string[] }
     * Returns: { stdout: string, stderr: string, exitCode: number }
     */
    @Command
    fun execute(invoke: Invoke) {
        val args = invoke.parseArgs(Args::class.java)

        if (!ensureInitialized()) {
            val ret = JSObject()
            ret.put("stdout", "")
            ret.put("stderr", notInitialized("YoutubeDL"))
            ret.put("exitCode", -1)
            invoke.resolve(ret)
            return
        }

        scope.launch {
            try {
                val request = YoutubeDLRequest(args.args.toList())
                val result = withContext(Dispatchers.IO) {
                    YoutubeDL.getInstance().execute(request)
                }
                val ret = JSObject()
                ret.put("stdout", result.out)
                ret.put("stderr", result.err)
                ret.put("exitCode", 0)
                invoke.resolve(ret)
            } catch (e: Throwable) {
                val ret = JSObject()
                ret.put("stdout", "")
                ret.put("stderr", e.message ?: "Unknown error")
                ret.put("exitCode", -1)
                invoke.resolve(ret)
            }
        }
    }

    /**
     * Get yt-dlp version.
     * Returns: { version: string }
     */
    @Command
    fun version(invoke: Invoke) {
        if (!ensureInitialized()) {
            val ret = JSObject()
            ret.put("version", "")
            invoke.resolve(ret)
            return
        }

        scope.launch {
            try {
                val ver = withContext(Dispatchers.IO) {
                    YoutubeDL.getInstance().version(activity)
                }
                val ret = JSObject()
                ret.put("version", ver ?: "")
                invoke.resolve(ret)
            } catch (e: Throwable) {
                val ret = JSObject()
                ret.put("version", "")
                invoke.resolve(ret)
            }
        }
    }

    /**
     * Update yt-dlp to latest version.
     * Returns: { success: boolean, message: string }
     */
    @Command
    fun update(invoke: Invoke) {
        if (!ensureInitialized()) {
            val ret = JSObject()
            ret.put("success", false)
            ret.put("message", notInitialized("YoutubeDL"))
            invoke.resolve(ret)
            return
        }

        scope.launch {
            try {
                withContext(Dispatchers.IO) {
                    YoutubeDL.getInstance().updateYoutubeDL(activity)
                }
                val ret = JSObject()
                ret.put("success", true)
                ret.put("message", "Updated successfully")
                invoke.resolve(ret)
            } catch (e: Throwable) {
                val ret = JSObject()
                ret.put("success", false)
                ret.put("message", e.message ?: "Update failed")
                invoke.resolve(ret)
            }
        }
    }

    /** Start / refresh foreground keep-alive while downloads are Active. */
    @Command
    fun startKeepAlive(invoke: Invoke) {
        val args = invoke.parseArgs(KeepAliveArgs::class.java)
        try {
            DownloadForegroundService.start(
                activity.applicationContext,
                args.title.ifBlank { "ArcHive downloads" },
                args.text.ifBlank { "Downloading…" },
                args.progress,
                args.pauseIds,
                args.cancelIds,
                args.jobIds,
                args.canPause,
                args.grouped,
                args.jobsJson.ifBlank { "[]" },
            )
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Throwable) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "startKeepAlive failed")
            invoke.resolve(ret)
        }
    }

    @Command
    fun updateKeepAlive(invoke: Invoke) {
        val args = invoke.parseArgs(KeepAliveArgs::class.java)
        try {
            DownloadForegroundService.update(
                activity.applicationContext,
                args.title.ifBlank { "ArcHive downloads" },
                args.text.ifBlank { "Downloading…" },
                args.progress,
                args.pauseIds,
                args.cancelIds,
                args.jobIds,
                args.canPause,
                args.grouped,
                args.jobsJson.ifBlank { "[]" },
            )
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Throwable) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "updateKeepAlive failed")
            invoke.resolve(ret)
        }
    }

    @Command
    fun stopKeepAlive(invoke: Invoke) {
        try {
            DownloadForegroundService.stop(activity.applicationContext)
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Throwable) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "stopKeepAlive failed")
            invoke.resolve(ret)
        }
    }

    /** Keep process alive while LAN web hosting is enabled (separate from downloads). */
    @Command
    fun startLanShareKeepAlive(invoke: Invoke) {
        val args = invoke.parseArgs(KeepAliveArgs::class.java)
        try {
            LanShareForegroundService.start(
                activity.applicationContext,
                args.title.ifBlank { "ArcHive LAN sharing" },
                args.text.ifBlank { "Serving library on your Wi-Fi" },
            )
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Throwable) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "startLanShareKeepAlive failed")
            invoke.resolve(ret)
        }
    }

    @Command
    fun stopLanShareKeepAlive(invoke: Invoke) {
        try {
            LanShareForegroundService.stop(activity.applicationContext)
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Throwable) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "stopLanShareKeepAlive failed")
            invoke.resolve(ret)
        }
    }

    /**
     * Open a local file in another app (video player, gallery, …) via
     * ACTION_VIEW. Android forbids file:// URIs across apps, so the file is
     * shared through the app's FileProvider (`${applicationId}.fileprovider`).
     */
    @Command
    fun openFile(invoke: Invoke) {
        val args = invoke.parseArgs(OpenFileArgs::class.java)
        val ret = JSObject()
        try {
            val file = File(args.path)
            if (!file.isFile) {
                ret.put("ok", false)
                ret.put("message", "File not found: ${args.path}")
                invoke.resolve(ret)
                return
            }
            val uri = androidx.core.content.FileProvider.getUriForFile(
                activity,
                "${activity.packageName}.fileprovider",
                file,
            )
            val mime = args.mime.ifBlank {
                android.webkit.MimeTypeMap.getSingleton()
                    .getMimeTypeFromExtension(file.extension.lowercase()) ?: "video/*"
            }
            val intent = android.content.Intent(android.content.Intent.ACTION_VIEW)
                .setDataAndType(uri, mime)
                .addFlags(android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
            activity.startActivity(android.content.Intent.createChooser(intent, "Open with"))
            ret.put("ok", true)
        } catch (e: Throwable) {
            Log.w("YtDlpPlugin", "openFile failed for ${args.path}", e)
            ret.put("ok", false)
            ret.put("message", e.message ?: e.javaClass.simpleName)
        }
        invoke.resolve(ret)
    }

    /**
     * Video fullscreen. wry's WebChromeClient cancels HTML5 fullscreen
     * (onShowCustomView), so the web player expands itself and asks for an
     * immersive window here: system bars hidden (swipe to peek) and, for
     * landscape video, a sensor-landscape orientation lock.
     */
    @Command
    fun setImmersive(invoke: Invoke) {
        val args = invoke.parseArgs(ImmersiveArgs::class.java)
        activity.runOnUiThread {
            val ret = JSObject()
            try {
                val window = activity.window
                val controller = androidx.core.view.WindowCompat.getInsetsController(
                    window,
                    window.decorView,
                )
                if (args.enabled) {
                    controller.systemBarsBehavior =
                        androidx.core.view.WindowInsetsControllerCompat
                            .BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    controller.hide(androidx.core.view.WindowInsetsCompat.Type.systemBars())
                    activity.requestedOrientation = if (args.landscape) {
                        android.content.pm.ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                    } else {
                        android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                    }
                } else {
                    controller.show(androidx.core.view.WindowInsetsCompat.Type.systemBars())
                    activity.requestedOrientation =
                        android.content.pm.ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                }
                ret.put("ok", true)
            } catch (e: Throwable) {
                Log.w("YtDlpPlugin", "setImmersive failed", e)
                ret.put("ok", false)
                ret.put("message", e.message ?: e.javaClass.simpleName)
            }
            invoke.resolve(ret)
        }
    }

    /** Schedule WorkManager to wake the app when network is available. */
    @Command
    fun schedulePendingResume(invoke: Invoke) {
        val args = invoke.parseArgs(ResumeArgs::class.java)
        try {
            PendingResumeWorker.schedule(activity.applicationContext, args.requireUnmetered)
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Throwable) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "schedulePendingResume failed")
            invoke.resolve(ret)
        }
    }

    /**
     * Take + clear a pending download-notification tap or Pause/Cancel action.
     * Pull model, same as ShareIntentPlugin.getSharedText.
     */
    @Command
    fun getPendingDownloadNotification(invoke: Invoke) {
        val taken = DownloadNotificationBridge.take()
        val ret = JSObject()
        ret.put("action", taken.action)
        ret.put("jobIds", taken.jobIds)
        ret.put("openDownloads", taken.openDownloads)
        invoke.resolve(ret)
    }

    @Command
    fun cancelPendingResume(invoke: Invoke) {
        try {
            PendingResumeWorker.cancel(activity.applicationContext)
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Throwable) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "cancelPendingResume failed")
            invoke.resolve(ret)
        }
    }

    /**
     * Share a text file (settings backup JSON) via the system share sheet.
     * Written to app cache + exposed through FileProvider: Web Share with
     * files and <a download> are both unreliable in the Android WebView, and
     * scoped storage forbids direct writes to shared Downloads.
     */
    @Command
    fun shareTextFile(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(ShareFileArgs::class.java)
            val safeName = args.filename.replace(Regex("[/\\\\]"), "_").take(128)
                .ifBlank { "archhive-backup.json" }
            val dir = File(activity.cacheDir, "shared").apply { mkdirs() }
            val file = File(dir, safeName)
            file.writeText(args.text)
            val uri = FileProvider.getUriForFile(
                activity, "${activity.packageName}.fileprovider", file
            )
            val send = Intent(Intent.ACTION_SEND).apply {
                type = args.mime.ifBlank { "application/json" }
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            activity.startActivity(Intent.createChooser(send, args.title.ifBlank { "Share backup" }))
            val ret = JSObject()
            ret.put("ok", true)
            invoke.resolve(ret)
        } catch (e: Exception) {
            Log.e("YtDlpPlugin", "shareTextFile failed", e)
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", e.message ?: "shareTextFile failed")
            invoke.resolve(ret)
        }
    }

    init {
        // MainActivity forwards the permission result to the live plugin instance.
        activePlugin = this
    }

    /**
     * Copy an on-device scene file into public Movies (videos) or Pictures
     * (images) via MediaStore, then open the system share sheet (R34).
     * Android 10+ uses scoped-storage RELATIVE_PATH + IS_PENDING; API 24-28
     * writes DATA under the public folder (WRITE_EXTERNAL_STORAGE, maxSdk 28).
     * On API 24-28 the dangerous permission is requested when the user taps Save;
     * the pending invoke resumes on grant and fails with a clear message on deny.
     * Args: { path, displayName, mime, share }
     * Returns: { ok, uri, displayName, message }
     */
    @Command
    fun saveToGallery(invoke: Invoke) {
        val args = invoke.parseArgs(SaveGalleryArgs::class.java)
        if (needsLegacyStoragePermission()) {
            requestLegacyStorageThenSave(invoke, args)
            return
        }
        executeSaveToGallery(invoke, args)
    }

    private fun needsLegacyStoragePermission(): Boolean {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            return false
        }
        return try {
            activity.checkSelfPermission(Manifest.permission.WRITE_EXTERNAL_STORAGE) !=
                PackageManager.PERMISSION_GRANTED
        } catch (_: Exception) {
            true
        }
    }

    private fun requestLegacyStorageThenSave(invoke: Invoke, args: SaveGalleryArgs) {
        synchronized(storageLock) {
            if (pendingGallerySave != null) {
                resolveSaveFailure(invoke, "Already waiting for storage permission")
                return
            }
            pendingGallerySave = PendingGallerySave(invoke, args)
        }
        val request = Runnable {
            try {
                activity.requestPermissions(
                    arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE),
                    STORAGE_PERMISSION_REQUEST,
                )
            } catch (e: Exception) {
                Log.w("YtDlpPlugin", "storage permission request failed", e)
                val pending = consumePendingGallerySave()
                if (pending != null) {
                    resolveSaveFailure(
                        pending.invoke,
                        e.message ?: "Could not request storage permission",
                    )
                }
            }
        }
        try {
            if (Looper.myLooper() == Looper.getMainLooper()) {
                request.run()
            } else {
                activity.runOnUiThread(request)
            }
        } catch (e: Exception) {
            Log.w("YtDlpPlugin", "could not post storage permission request", e)
            val pending = consumePendingGallerySave()
            if (pending != null) {
                resolveSaveFailure(
                    pending.invoke,
                    e.message ?: "Could not request storage permission",
                )
            }
        }
    }

    private fun executeSaveToGallery(invoke: Invoke, args: SaveGalleryArgs) {
        scope.launch {
            val ret = JSObject()
            try {
                val file = File(args.path)
                if (!file.isFile) {
                    ret.put("ok", false)
                    ret.put("message", "File not found: ${args.path}")
                    invoke.resolve(ret)
                    return@launch
                }
                val mime = args.mime.ifBlank { mimeForFile(file) }
                val displayName = sanitizeDisplayName(args.displayName, file)
                val uri = withContext(Dispatchers.IO) {
                    insertMediaStore(file, displayName, mime)
                }
                if (args.share) {
                    withContext(Dispatchers.Main) {
                        shareMediaUri(uri, mime, displayName)
                    }
                }
                ret.put("ok", true)
                ret.put("uri", uri.toString())
                ret.put("displayName", displayName)
                invoke.resolve(ret)
            } catch (e: Throwable) {
                Log.w("YtDlpPlugin", "saveToGallery failed for ${args.path}", e)
                ret.put("ok", false)
                ret.put("message", e.message ?: e.javaClass.simpleName)
                invoke.resolve(ret)
            }
        }
    }

    private fun resolveSaveFailure(invoke: Invoke, message: String) {
        val ret = JSObject()
        ret.put("ok", false)
        ret.put("message", message)
        invoke.resolve(ret)
    }

    private fun mimeForFile(file: File): String {
        val ext = file.extension.lowercase()
        val fromMap = MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)
        if (!fromMap.isNullOrBlank()) {
            return fromMap
        }
        return when (ext) {
            "jpg", "jpeg", "png", "webp", "gif", "bmp" -> "image/*"
            else -> "video/*"
        }
    }

    private fun sanitizeDisplayName(requested: String, file: File): String {
        val fallback = file.name.ifBlank { "scene" }
        val raw = requested.trim().ifBlank { fallback }
        val cleaned = raw.replace(Regex("[/\\\\:*?\"<>|\\u0000-\\u001F]"), "_")
            .trim()
            .trim('.')
            .ifBlank { fallback }
        val withExt = if (cleaned.contains('.')) {
            cleaned
        } else if (file.extension.isNotBlank()) {
            "$cleaned.${file.extension}"
        } else {
            cleaned
        }
        return withExt.take(128)
    }

    private fun insertMediaStore(file: File, displayName: String, mime: String): Uri {
        val resolver = activity.applicationContext.contentResolver
        val isImage = mime.startsWith("image/")
        val collection = mediaCollection(isImage)
        val values = ContentValues()
        values.put(MediaStore.MediaColumns.DISPLAY_NAME, displayName)
        values.put(MediaStore.MediaColumns.MIME_TYPE, mime)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val folder = if (isImage) {
                Environment.DIRECTORY_PICTURES
            } else {
                Environment.DIRECTORY_MOVIES
            }
            values.put(MediaStore.MediaColumns.RELATIVE_PATH, "$folder/ArcHive")
            values.put(MediaStore.MediaColumns.IS_PENDING, 1)
        } else {
            val publicRoot = Environment.getExternalStoragePublicDirectory(
                if (isImage) Environment.DIRECTORY_PICTURES else Environment.DIRECTORY_MOVIES,
            )
            val dir = File(publicRoot, "ArcHive")
            if (!dir.exists() && !dir.mkdirs()) {
                throw IllegalStateException("Could not create ${dir.absolutePath}")
            }
            values.put(MediaStore.MediaColumns.DATA, uniqueFile(dir, displayName).absolutePath)
        }
        val uri = resolver.insert(collection, values)
            ?: throw IllegalStateException("MediaStore insert failed")
        try {
            resolver.openOutputStream(uri)?.use { out ->
                file.inputStream().use { input -> input.copyTo(out) }
            } ?: throw IllegalStateException("Could not open MediaStore output")
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val done = ContentValues()
                done.put(MediaStore.MediaColumns.IS_PENDING, 0)
                resolver.update(uri, done, null, null)
            } else {
                val dataPath = values.getAsString(MediaStore.MediaColumns.DATA)
                if (!dataPath.isNullOrBlank()) {
                    MediaScannerConnection.scanFile(
                        activity.applicationContext,
                        arrayOf(dataPath),
                        arrayOf(mime),
                        null,
                    )
                }
            }
            return uri
        } catch (e: Exception) {
            try {
                resolver.delete(uri, null, null)
            } catch (_: Exception) {
            }
            throw e
        }
    }

    private fun mediaCollection(isImage: Boolean): Uri {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            if (isImage) {
                MediaStore.Images.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            } else {
                MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            }
        } else if (isImage) {
            MediaStore.Images.Media.EXTERNAL_CONTENT_URI
        } else {
            MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        }
    }

    private fun uniqueFile(dir: File, displayName: String): File {
        val direct = File(dir, displayName)
        if (!direct.exists()) {
            return direct
        }
        val dot = displayName.lastIndexOf('.')
        val stem = if (dot > 0) displayName.substring(0, dot) else displayName
        val ext = if (dot > 0) displayName.substring(dot) else ""
        var n = 1
        while (n < 1000) {
            val candidate = File(dir, "$stem ($n)$ext")
            if (!candidate.exists()) {
                return candidate
            }
            n += 1
        }
        return File(dir, "$stem (${System.currentTimeMillis()})$ext")
    }

    private fun shareMediaUri(uri: Uri, mime: String, title: String) {
        val send = Intent(Intent.ACTION_SEND).apply {
            type = mime
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_SUBJECT, title)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        activity.startActivity(Intent.createChooser(send, "Share"))
    }

    /**
     * Command payload. Plain class with a JVM no-arg constructor + setter so
     * Jackson (no Kotlin module on the Tauri side) can bind {"args": [...]}.
     */
    class Args @JvmOverloads constructor(var args: Array<String> = emptyArray())

    class MediaArgs @JvmOverloads constructor(
        var tool: String = "ffmpeg",
        var args: Array<String> = emptyArray(),
    )

    class KeepAliveArgs @JvmOverloads constructor(
        var title: String = "ArcHive downloads",
        var text: String = "Downloading…",
        var progress: Int = -1,
        var pauseIds: String = "",
        var cancelIds: String = "",
        var jobIds: String = "",
        var canPause: Boolean = true,
        var grouped: Boolean = false,
        var jobsJson: String = "[]",
    )

    class ResumeArgs @JvmOverloads constructor(
        var requireUnmetered: Boolean = false,
    )

    class ImmersiveArgs @JvmOverloads constructor(
        var enabled: Boolean = false,
        var landscape: Boolean = true,
    )

    class OpenFileArgs @JvmOverloads constructor(
        var path: String = "",
        var mime: String = "",
    )

    class ShareFileArgs @JvmOverloads constructor(
        var filename: String = "archhive-backup.json",
        var text: String = "",
        var mime: String = "application/json",
        var title: String = "Share backup",
    )

    class SaveGalleryArgs @JvmOverloads constructor(
        var path: String = "",
        var displayName: String = "",
        var mime: String = "",
        var share: Boolean = true,
    )

    private class PendingGallerySave(
        val invoke: Invoke,
        val args: SaveGalleryArgs,
    )

    companion object {
        /** Distinct from other runtime requests; scoped to the API 24-28 gallery write. */
        const val STORAGE_PERMISSION_REQUEST: Int = 24028

        private const val STORAGE_DENIED_MESSAGE =
            "Storage permission denied. Save to Movies needs storage permission on Android 7-9; grant it and try again."

        private val storageLock = Any()

        @Volatile
        private var activePlugin: YtDlpPlugin? = null

        @Volatile
        private var pendingGallerySave: PendingGallerySave? = null

        private fun consumePendingGallerySave(): PendingGallerySave? {
            synchronized(storageLock) {
                val pending = pendingGallerySave
                pendingGallerySave = null
                return pending
            }
        }

        /**
         * Resume or fail the save that asked for WRITE_EXTERNAL_STORAGE.
         * Returns false when [requestCode] belongs to another request.
         * MainActivity must call super first, then this.
         */
        @JvmStatic
        fun handleStoragePermissionResult(
            requestCode: Int,
            permissions: Array<String>,
            grantResults: IntArray,
        ): Boolean {
            if (requestCode != STORAGE_PERMISSION_REQUEST) {
                return false
            }
            val pending = consumePendingGallerySave() ?: return true
            val plugin = activePlugin
            val granted = storagePermissionGranted(permissions, grantResults)
            if (granted && plugin != null) {
                plugin.executeSaveToGallery(pending.invoke, pending.args)
            } else if (granted) {
                pluginResolveDenied(pending.invoke, "Storage permission granted, but the app was restarted. Try Save to Movies again.")
            } else {
                pluginResolveDenied(pending.invoke, STORAGE_DENIED_MESSAGE)
            }
            return true
        }

        private fun storagePermissionGranted(
            permissions: Array<String>,
            grantResults: IntArray,
        ): Boolean {
            if (grantResults.isEmpty()) {
                return false
            }
            val index = permissions.indexOf(Manifest.permission.WRITE_EXTERNAL_STORAGE)
            val resultIndex = if (index >= 0) index else 0
            return resultIndex < grantResults.size &&
                grantResults[resultIndex] == PackageManager.PERMISSION_GRANTED
        }

        private fun pluginResolveDenied(invoke: Invoke, message: String) {
            val ret = JSObject()
            ret.put("ok", false)
            ret.put("message", message)
            invoke.resolve(ret)
        }
    }
}
