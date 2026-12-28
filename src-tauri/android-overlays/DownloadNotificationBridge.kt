package com.archhive.app

import android.content.Intent
import android.util.Log

/**
 * Static pending slot for download-notification taps and Pause/Cancel actions.
 *
 * Same pull model as [ShareIntentPlugin]: the shade stores an action, and the
 * frontend takes it via `consume_download_notification`. Cold start, warm
 * start, and a backgrounded WebView all work because the slot survives until
 * the next poll.
 */
object DownloadNotificationBridge {
    private const val TAG = "DownloadNotifBridge"

    const val ACTION_PAUSE = "pause"
    const val ACTION_CANCEL = "cancel"

    const val EXTRA_OPEN_DOWNLOADS = "archhive_open_downloads"
    const val EXTRA_NOTIF_ACTION = "archhive_download_action"
    const val EXTRA_JOB_IDS = "archhive_download_job_ids"

    @Volatile
    private var pendingAction: String? = null

    @Volatile
    private var pendingJobIds: String = ""

    @Volatile
    private var pendingOpenDownloads: Boolean = false

    @JvmStatic
    fun setPendingFromIntent(intent: Intent?) {
        if (intent == null) return
        try {
            if (intent.getBooleanExtra(EXTRA_OPEN_DOWNLOADS, false)) {
                setOpenDownloads()
            }
            val action = intent.getStringExtra(EXTRA_NOTIF_ACTION)?.trim().orEmpty()
            if (action == ACTION_PAUSE || action == ACTION_CANCEL) {
                setPendingAction(action, intent.getStringExtra(EXTRA_JOB_IDS).orEmpty())
            }
        } catch (e: Exception) {
            Log.w(TAG, "setPendingFromIntent failed", e)
        }
    }

    @Synchronized
    fun setOpenDownloads() {
        pendingOpenDownloads = true
        Log.i(TAG, "pending open Downloads")
    }

    @Synchronized
    fun setPendingAction(action: String, jobIds: String) {
        pendingAction = action
        pendingJobIds = jobIds.trim()
        // Pause/cancel from a dead process still needs the UI so the queue
        // commands can run; tapping through is the fallback.
        pendingOpenDownloads = true
        Log.i(TAG, "pending download action=$action ids=${pendingJobIds.length} chars")
    }

    data class Pending(
        val action: String,
        val jobIds: String,
        val openDownloads: Boolean,
    )

    @Synchronized
    fun take(): Pending {
        val taken = Pending(
            action = pendingAction.orEmpty(),
            jobIds = pendingJobIds,
            openDownloads = pendingOpenDownloads,
        )
        pendingAction = null
        pendingJobIds = ""
        pendingOpenDownloads = false
        return taken
    }
}
