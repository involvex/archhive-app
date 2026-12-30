package com.archhive.app

import android.app.Activity
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.WindowManager
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Blocks screenshots and recents thumbnails while App Lock or Private Mode is on (R51).
 *
 * The last requested state is stored in SharedPreferences so [applyStored] can set
 * FLAG_SECURE in MainActivity.onCreate, before the webview hydrates settings.
 * JS calls `setSecure` whenever those settings change. The flag is never always-on:
 * turning both features off clears it.
 */
@TauriPlugin
class ScreenshotGuardPlugin(private val activity: Activity) : Plugin(activity) {

    @InvokeArg
    class SetSecureArgs {
        var enabled: Boolean = false
    }

    companion object {
        private const val TAG = "ScreenshotGuardPlugin"
        private const val PREFS = "archhive_privacy"
        private const val KEY = "screenshot_guard"

        /** Re-apply the last persisted flag. Safe to call from MainActivity.onCreate. */
        @JvmStatic
        fun applyStored(activity: Activity) {
            val enabled = activity
                .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .getBoolean(KEY, false)
            applyFlag(activity, enabled)
        }

        private fun persist(context: Context, enabled: Boolean) {
            context
                .getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                .edit()
                .putBoolean(KEY, enabled)
                .apply()
        }

        private fun applyFlag(activity: Activity, enabled: Boolean) {
            val window = activity.window ?: return
            if (enabled) {
                window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            } else {
                window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
            }
        }
    }

    @Command
    fun setSecure(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(SetSecureArgs::class.java)
        } catch (e: Exception) {
            Log.w(TAG, "setSecure: bad args: ${e.message}")
            invoke.reject("bad args: ${e.message}")
            return
        }

        val enabled = args.enabled
        val latch = CountDownLatch(1)
        var error: String? = null
        val apply = Runnable {
            try {
                persist(activity, enabled)
                applyFlag(activity, enabled)
            } catch (e: Exception) {
                error = e.message ?: "screenshot guard failed"
            } finally {
                latch.countDown()
            }
        }

        if (Looper.myLooper() == Looper.getMainLooper()) {
            apply.run()
        } else {
            activity.runOnUiThread(apply)
            val finished = try {
                latch.await(3, TimeUnit.SECONDS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
                false
            }
            if (!finished) {
                invoke.reject("timed out applying screenshot guard")
                return
            }
        }

        val failure = error
        if (failure != null) {
            invoke.reject(failure)
            return
        }

        val ret = JSObject()
        ret.put("ok", true)
        ret.put("enabled", enabled)
        invoke.resolve(ret)
    }
}
