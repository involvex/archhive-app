package com.archhive.app

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.util.Log
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

/**
 * Share-target bridge for Android ACTION_SEND / ACTION_SEND_MULTIPLE (text/plain)
 * and ACTION_VIEW (http/https URLs and video files).
 *
 * ArcHive appears in the Android share sheet. Chrome / Pornhub / any app sharing
 * a video URL lands in MainActivity, which forwards the intent here via
 * [setPendingFromIntent]. The webview pulls it with `getSharedText` (take + clear),
 * so cold-start (onCreate) and warm-share (onNewIntent) both work even if the
 * JS side was not listening yet.
 *
 * ACTION_VIEW uses the same pending slot and queue-prefill path as SEND.
 * http/https data is stored as the URL. A content:// or file:// video is copied
 * into app cache while the intent grant is still valid, then stored as a file URL.
 *
 * Pure pull model on purpose: no JS event emission from Kotlin, the frontend
 * polls `get_pending_share` on boot, on focus, and on an interval.
 */
@TauriPlugin
class ShareIntentPlugin(private val activity: Activity) : Plugin(activity) {

    companion object {
        private const val TAG = "ShareIntentPlugin"
        private const val MAX_CHARS = 32_768
        private const val MAX_COPY_BYTES = 512L * 1024L * 1024L

        @Volatile
        private var pending: String? = null

        @Volatile
        private var appContext: Context? = null

        /** Stash an application context so ACTION_VIEW can copy a content URI on cold start. */
        @JvmStatic
        fun attach(context: Context) {
            appContext = context.applicationContext
        }

        /**
         * Called from MainActivity.onCreate / onNewIntent (same package, no import needed).
         * Accepts SEND, SEND_MULTIPLE, and VIEW.
         */
        @JvmStatic
        fun setPendingFromIntent(intent: Intent?) {
            if (intent == null) return
            val action = intent.action ?: return
            try {
                when (action) {
                    Intent.ACTION_SEND -> {
                        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
                        val subject = intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT)?.toString()
                        val data = intent.dataString
                        val combined = listOfNotNull(
                            subject?.takeIf { it.isNotBlank() },
                            text?.takeIf { it.isNotBlank() },
                            data?.takeIf { it.isNotBlank() && (text == null || !text.contains(it)) },
                        ).joinToString("\n").trim()
                        if (combined.isNotBlank()) {
                            setPending(combined)
                        }
                    }
                    Intent.ACTION_SEND_MULTIPLE -> {
                        val texts = readMultipleTexts(intent)
                        val combined = texts.joinToString("\n").trim()
                        if (combined.isNotBlank()) {
                            setPending(combined)
                        }
                    }
                    Intent.ACTION_VIEW -> {
                        val combined = viewPayload(intent)
                        if (combined.isNotBlank()) {
                            setPending(combined)
                        }
                    }
                    else -> return
                }
            } catch (e: Exception) {
                Log.w(TAG, "setPendingFromIntent failed", e)
            }
        }

        private fun viewPayload(intent: Intent): String {
            val extra = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.trim().orEmpty()
            val data = intent.data
            val fromData = data?.let { materialize(it) }.orEmpty()
            val httpExtra = extra.takeIf { looksLikeHttp(it) }
            return listOfNotNull(
                httpExtra,
                fromData.takeIf { it.isNotBlank() && (httpExtra == null || !httpExtra.contains(it)) },
                extra.takeIf { httpExtra == null && it.isNotBlank() && it != fromData },
            ).distinct().joinToString("\n").trim()
        }

        private fun looksLikeHttp(text: String): Boolean {
            return text.contains("http://", ignoreCase = true) ||
                text.contains("https://", ignoreCase = true)
        }

        private fun materialize(uri: Uri): String {
            val scheme = uri.scheme?.lowercase().orEmpty()
            if (scheme == "http" || scheme == "https") {
                return uri.toString()
            }
            if (scheme == "file") {
                val path = uri.path
                return if (!path.isNullOrBlank()) "file://$path" else uri.toString()
            }
            if (scheme != "content") {
                return uri.toString()
            }
            val ctx = appContext ?: return uri.toString()
            return try {
                copyContentUri(ctx, uri) ?: uri.toString()
            } catch (e: Exception) {
                Log.w(TAG, "copy view uri failed", e)
                uri.toString()
            }
        }

        private fun copyContentUri(ctx: Context, uri: Uri): String? {
            val size = querySize(ctx, uri)
            if (size != null && size > MAX_COPY_BYTES) {
                Log.i(TAG, "view uri too large to copy ($size bytes); keeping the content URI")
                return uri.toString()
            }
            val name = queryName(ctx, uri) ?: "shared-media"
            val safe = name.replace(Regex("[\\\\/:*?\"<>|]"), "_").take(120).ifBlank { "shared-media" }
            val dir = File(ctx.cacheDir, "view-share")
            if (!dir.exists() && !dir.mkdirs()) {
                return null
            }
            val dest = File(dir, "${System.currentTimeMillis()}-$safe")
            val copied = ctx.contentResolver.openInputStream(uri)?.use { input ->
                dest.outputStream().use { output ->
                    val buffer = ByteArray(64 * 1024)
                    var total = 0L
                    while (true) {
                        val read = input.read(buffer)
                        if (read < 0) break
                        total += read
                        if (total > MAX_COPY_BYTES) {
                            dest.delete()
                            Log.i(TAG, "view uri exceeded copy cap; keeping the content URI")
                            return uri.toString()
                        }
                        output.write(buffer, 0, read)
                    }
                    true
                }
            } ?: false
            if (!copied || !dest.isFile || dest.length() == 0L) {
                dest.delete()
                return null
            }
            return dest.toURI().toString()
        }

        private fun queryName(ctx: Context, uri: Uri): String? {
            return queryColumn(ctx, uri, OpenableColumns.DISPLAY_NAME)
        }

        private fun querySize(ctx: Context, uri: Uri): Long? {
            return try {
                ctx.contentResolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                    if (!cursor.moveToFirst()) return null
                    val idx = cursor.getColumnIndex(OpenableColumns.SIZE)
                    if (idx < 0 || cursor.isNull(idx)) null else cursor.getLong(idx).takeIf { it >= 0L }
                }
            } catch (_: Exception) {
                null
            }
        }

        private fun queryColumn(ctx: Context, uri: Uri, column: String): String? {
            return try {
                ctx.contentResolver.query(uri, arrayOf(column), null, null, null)?.use { cursor ->
                    if (!cursor.moveToFirst()) return null
                    val idx = cursor.getColumnIndex(column)
                    if (idx < 0 || cursor.isNull(idx)) null else cursor.getString(idx)
                }
            } catch (_: Exception) {
                null
            }
        }

        private fun readMultipleTexts(intent: Intent): List<String> {
            val out = mutableListOf<String>()
            try {
                intent.getStringArrayListExtra(Intent.EXTRA_TEXT)?.let { out.addAll(it) }
            } catch (_: Exception) {
            }
            if (out.isEmpty()) {
                try {
                    @Suppress("DEPRECATION")
                    val seq = intent.getCharSequenceArrayListExtra(Intent.EXTRA_TEXT)
                    seq?.forEach { out.add(it.toString()) }
                } catch (_: Exception) {
                }
            }
            if (out.isEmpty()) {
                intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()?.let {
                    if (it.isNotBlank()) out.add(it)
                }
            }
            return out.map { it.trim() }.filter { it.isNotBlank() }
        }

        @Synchronized
        private fun setPending(text: String) {
            val trimmed = text.trim().take(MAX_CHARS)
            if (trimmed.isBlank()) return
            pending = if (pending.isNullOrBlank()) {
                trimmed
            } else {
                // Append follow-up shares instead of dropping the earlier one.
                (pending!!.trimEnd() + "\n" + trimmed).take(MAX_CHARS)
            }
            Log.i(TAG, "pending share stored (${pending!!.length} chars)")
        }

        @Synchronized
        private fun takePending(): String? {
            val current = pending?.trim()?.takeIf { it.isNotBlank() }
            pending = null
            return current
        }
    }

    /**
     * Take + clear the pending shared text. Returns { text: string } ("" when none).
     */
    @Command
    fun getSharedText(invoke: Invoke) {
        val ret = JSObject()
        ret.put("text", takePending() ?: "")
        invoke.resolve(ret)
    }

    @Command
    fun clearSharedText(invoke: Invoke) {
        takePending()
        val ret = JSObject()
        ret.put("ok", true)
        invoke.resolve(ret)
    }
}
