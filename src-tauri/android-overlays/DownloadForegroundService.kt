package com.archhive.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import org.json.JSONArray

/**
 * Foreground service that keeps the ArcHive process alive while downloads are
 * active, queued, or waiting for Wi-Fi / battery. Started/stopped from
 * [YtDlpPlugin] keep-alive commands.
 *
 * Notification tap opens the Downloads page. Pause/Cancel actions stash a
 * pending command on [DownloadNotificationBridge] and bring the activity
 * forward so the existing `pause_download` / `cancel_download` IPC can run.
 */
class DownloadForegroundService : Service() {

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val action = intent?.action
        if (action == SERVICE_ACTION_PAUSE || action == SERVICE_ACTION_CANCEL) {
            val jobIds = intent.getStringExtra(EXTRA_JOB_IDS)
                ?: lastJobIds
            val bridgeAction = if (action == SERVICE_ACTION_PAUSE) {
                DownloadNotificationBridge.ACTION_PAUSE
            } else {
                DownloadNotificationBridge.ACTION_CANCEL
            }
            DownloadNotificationBridge.setPendingAction(bridgeAction, jobIds)
            bringAppForward(openDownloads = true)
            // startForegroundService requires a startForeground call even for
            // action intents; reuse the last posted payload.
            postForeground()
            return START_STICKY
        }

        lastTitle = intent?.getStringExtra(EXTRA_TITLE) ?: lastTitle
        lastText = intent?.getStringExtra(EXTRA_TEXT) ?: lastText
        lastProgress = intent?.getIntExtra(EXTRA_PROGRESS, lastProgress) ?: lastProgress
        lastPauseIds = intent?.getStringExtra(EXTRA_PAUSE_IDS) ?: lastPauseIds
        lastCancelIds = intent?.getStringExtra(EXTRA_CANCEL_IDS) ?: lastCancelIds
        lastJobIds = intent?.getStringExtra(EXTRA_JOB_IDS) ?: lastJobIds
        lastCanPause = intent?.getBooleanExtra(EXTRA_CAN_PAUSE, lastCanPause) ?: lastCanPause
        lastGrouped = intent?.getBooleanExtra(EXTRA_GROUPED, lastGrouped) ?: lastGrouped
        lastJobsJson = intent?.getStringExtra(EXTRA_JOBS_JSON) ?: lastJobsJson

        postForeground()
        return START_STICKY
    }

    private fun postForeground() {
        ensureChannel()
        val notification = buildSummaryNotification()
        if (Build.VERSION.SDK_INT >= 29) {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                notification,
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        } else {
            @Suppress("DEPRECATION")
            startForeground(NOTIFICATION_ID, notification)
        }
        postChildNotifications()
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val mgr = getSystemService(NotificationManager::class.java) ?: return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Download progress",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "Ongoing download status"
        }
        mgr.createNotificationChannel(channel)
    }

    private fun tapPendingIntent(requestCode: Int): PendingIntent {
        val launch = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or
                Intent.FLAG_ACTIVITY_CLEAR_TOP or
                Intent.FLAG_ACTIVITY_NEW_TASK
            putExtra(DownloadNotificationBridge.EXTRA_OPEN_DOWNLOADS, true)
        }
        return PendingIntent.getActivity(
            this,
            requestCode,
            launch,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
    }

    private fun actionPendingIntent(
        serviceAction: String,
        jobIds: String,
        requestCode: Int,
    ): PendingIntent {
        val intent = Intent(this, DownloadForegroundService::class.java).apply {
            action = serviceAction
            putExtra(EXTRA_JOB_IDS, jobIds)
        }
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            PendingIntent.getForegroundService(this, requestCode, intent, flags)
        } else {
            PendingIntent.getService(this, requestCode, intent, flags)
        }
    }

    private fun buildSummaryNotification(): Notification {
        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setContentTitle(lastTitle)
            .setContentText(lastText)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(tapPendingIntent(REQUEST_TAP_SUMMARY))
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setGroup(GROUP_KEY)
            .setGroupSummary(lastGrouped)
        if (lastProgress in 0..100) {
            builder.setProgress(100, lastProgress, false)
        } else {
            builder.setProgress(0, 0, true)
        }
        if (lastCanPause && lastPauseIds.isNotBlank()) {
            builder.addAction(
                0,
                "Pause",
                actionPendingIntent(SERVICE_ACTION_PAUSE, lastPauseIds, REQUEST_PAUSE_SUMMARY),
            )
        }
        if (lastCancelIds.isNotBlank()) {
            builder.addAction(
                0,
                "Cancel",
                actionPendingIntent(SERVICE_ACTION_CANCEL, lastCancelIds, REQUEST_CANCEL_SUMMARY),
            )
        }
        return builder.build()
    }

    private fun postChildNotifications() {
        val mgr = getSystemService(NotificationManager::class.java) ?: return
        val nextIds = mutableSetOf<Int>()
        if (lastGrouped) {
            val jobs = parseJobs(lastJobsJson)
            jobs.forEachIndexed { index, job ->
                val id = CHILD_NOTIFICATION_BASE + index
                nextIds.add(id)
                val builder = NotificationCompat.Builder(this, CHANNEL_ID)
                    .setContentTitle(job.title)
                    .setContentText("${job.progress}%")
                    .setSmallIcon(android.R.drawable.stat_sys_download)
                    .setOngoing(true)
                    .setOnlyAlertOnce(true)
                    .setContentIntent(tapPendingIntent(REQUEST_TAP_CHILD_BASE + index))
                    .setCategory(NotificationCompat.CATEGORY_PROGRESS)
                    .setGroup(GROUP_KEY)
                    .setProgress(100, job.progress.coerceIn(0, 100), false)
                if (lastCanPause) {
                    builder.addAction(
                        0,
                        "Pause",
                        actionPendingIntent(
                            SERVICE_ACTION_PAUSE,
                            job.id,
                            REQUEST_PAUSE_CHILD_BASE + index,
                        ),
                    )
                }
                builder.addAction(
                    0,
                    "Cancel",
                    actionPendingIntent(
                        SERVICE_ACTION_CANCEL,
                        job.id,
                        REQUEST_CANCEL_CHILD_BASE + index,
                    ),
                )
                mgr.notify(id, builder.build())
            }
        }
        for (stale in lastChildIds) {
            if (stale !in nextIds) {
                mgr.cancel(stale)
            }
        }
        lastChildIds = nextIds
    }

    private fun bringAppForward(openDownloads: Boolean) {
        try {
            val launch = Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_NEW_TASK
                if (openDownloads) {
                    putExtra(DownloadNotificationBridge.EXTRA_OPEN_DOWNLOADS, true)
                }
            }
            startActivity(launch)
        } catch (e: Exception) {
            android.util.Log.w("DownloadFgService", "bringAppForward failed", e)
        }
    }

    private data class ChildJob(val id: String, val title: String, val progress: Int)

    private fun parseJobs(raw: String): List<ChildJob> {
        if (raw.isBlank()) return emptyList()
        return try {
            val arr = JSONArray(raw)
            buildList {
                for (i in 0 until arr.length()) {
                    val obj = arr.optJSONObject(i) ?: continue
                    val id = obj.optString("id").trim()
                    if (id.isEmpty()) continue
                    add(
                        ChildJob(
                            id = id,
                            title = obj.optString("title").ifBlank { "Downloading" },
                            progress = obj.optInt("progress", 0),
                        ),
                    )
                }
            }
        } catch (_: Exception) {
            emptyList()
        }
    }

    override fun onDestroy() {
        val mgr = getSystemService(NotificationManager::class.java)
        for (id in lastChildIds) {
            mgr?.cancel(id)
        }
        lastChildIds = emptySet()
        super.onDestroy()
    }

    companion object {
        const val CHANNEL_ID = "archhive-downloads-progress"
        const val NOTIFICATION_ID = 5501
        const val CHILD_NOTIFICATION_BASE = 5600
        const val GROUP_KEY = "archhive.downloads"
        const val EXTRA_TITLE = "title"
        const val EXTRA_TEXT = "text"
        const val EXTRA_PROGRESS = "progress"
        const val EXTRA_PAUSE_IDS = "pauseIds"
        const val EXTRA_CANCEL_IDS = "cancelIds"
        const val EXTRA_JOB_IDS = "jobIds"
        const val EXTRA_CAN_PAUSE = "canPause"
        const val EXTRA_GROUPED = "grouped"
        const val EXTRA_JOBS_JSON = "jobsJson"

        const val SERVICE_ACTION_PAUSE = "com.archhive.app.DOWNLOAD_FG_PAUSE"
        const val SERVICE_ACTION_CANCEL = "com.archhive.app.DOWNLOAD_FG_CANCEL"

        private const val REQUEST_TAP_SUMMARY = 5501
        private const val REQUEST_PAUSE_SUMMARY = 5502
        private const val REQUEST_CANCEL_SUMMARY = 5503
        private const val REQUEST_TAP_CHILD_BASE = 5700
        private const val REQUEST_PAUSE_CHILD_BASE = 5800
        private const val REQUEST_CANCEL_CHILD_BASE = 5900

        @Volatile private var lastTitle: String = "ArcHive downloads"
        @Volatile private var lastText: String = "Downloading…"
        @Volatile private var lastProgress: Int = -1
        @Volatile private var lastPauseIds: String = ""
        @Volatile private var lastCancelIds: String = ""
        @Volatile private var lastJobIds: String = ""
        @Volatile private var lastCanPause: Boolean = true
        @Volatile private var lastGrouped: Boolean = false
        @Volatile private var lastJobsJson: String = "[]"
        @Volatile private var lastChildIds: Set<Int> = emptySet()

        fun start(
            context: Context,
            title: String,
            text: String,
            progress: Int = -1,
            pauseIds: String = "",
            cancelIds: String = "",
            jobIds: String = "",
            canPause: Boolean = true,
            grouped: Boolean = false,
            jobsJson: String = "[]",
        ) {
            val intent = Intent(context, DownloadForegroundService::class.java).apply {
                putExtra(EXTRA_TITLE, title)
                putExtra(EXTRA_TEXT, text)
                putExtra(EXTRA_PROGRESS, progress)
                putExtra(EXTRA_PAUSE_IDS, pauseIds)
                putExtra(EXTRA_CANCEL_IDS, cancelIds)
                putExtra(EXTRA_JOB_IDS, jobIds)
                putExtra(EXTRA_CAN_PAUSE, canPause)
                putExtra(EXTRA_GROUPED, grouped)
                putExtra(EXTRA_JOBS_JSON, jobsJson)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }

        fun update(
            context: Context,
            title: String,
            text: String,
            progress: Int = -1,
            pauseIds: String = "",
            cancelIds: String = "",
            jobIds: String = "",
            canPause: Boolean = true,
            grouped: Boolean = false,
            jobsJson: String = "[]",
        ) {
            start(
                context,
                title,
                text,
                progress,
                pauseIds,
                cancelIds,
                jobIds,
                canPause,
                grouped,
                jobsJson,
            )
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, DownloadForegroundService::class.java))
        }
    }
}
