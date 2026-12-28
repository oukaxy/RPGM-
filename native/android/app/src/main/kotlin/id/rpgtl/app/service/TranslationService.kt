package id.rpgtl.app.service

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import id.rpgtl.app.MainActivity
import id.rpgtl.app.RpgtlApp
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull

class TranslationService : Service() {

    private var wakeLock: PowerManager.WakeLock? = null
    private lateinit var notifManager: NotificationManagerCompat

    private val app: RpgtlApp
        get() = application as RpgtlApp

    override fun onCreate() {
        super.onCreate()
        notifManager = NotificationManagerCompat.from(this)
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, WAKE_LOCK_TAG).apply {
            setReferenceCounted(false)
        }
        app.bindServiceWakeLock(::acquireWakeLock, ::releaseWakeLock)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_PAUSE -> {
                app.coordinator.pause()
                return START_NOT_STICKY
            }
            ACTION_START -> {
                val req = app.coordinator.consumePendingRequest() ?: run {
                    if (!app.coordinator.isRunning()) stopSelf(startId)
                    return START_NOT_STICKY
                }
                if (app.coordinator.isRunning()) {
                    return START_NOT_STICKY
                }
                val initial = buildProgressNotification(0L, 0L, "Menyiapkan...", null)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    startForeground(
                        NOTIF_ID_PROGRESS,
                        initial,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
                    )
                } else {
                    startForeground(NOTIF_ID_PROGRESS, initial)
                }
                val sink = createNotificationSink()
                val started = app.coordinator.start(req, sink)
                if (!started && !app.coordinator.isRunning()) {
                    stopSelf(startId)
                }
            }
        }
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        // Android 15 dataSync quota reached: pause gracefully, wait briefly for SQLite flush, and exit cleanly.
        val flushed = runBlocking {
            withTimeoutOrNull(TIMEOUT_FLUSH_MS) {
                app.coordinator.handleAndroid15Timeout()
                true
            }
        }
        if (flushed == null) {
            runCatching {
                postAlertNotification(
                    "Terjemahan dijeda (kuota Android)",
                    "Batas waktu latar belakang Android 15 tercapai. Buka aplikasi untuk melanjutkan progres tersimpan.",
                )
            }
        }
        releaseWakeLock()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        // Keep translating in the foreground even if user swipes the app away from Recents.
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        app.unbindServiceWakeLock()
        releaseWakeLock()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    fun acquireWakeLock() {
        val wl = wakeLock ?: return
        if (!wl.isHeld) {
            wl.acquire(MAX_WAKE_LOCK_MS)
        }
    }

    fun releaseWakeLock() {
        val wl = wakeLock ?: return
        if (wl.isHeld) {
            wl.release()
        }
    }

    private fun createNotificationSink(): NotificationSink = object : NotificationSink {
        private val inner = SafeNotificationSink(
            update = { done, total, phase, etaSec ->
                notifManager.notify(
                    NOTIF_ID_PROGRESS,
                    buildProgressNotification(done, total, phase, etaSec),
                )
            },
            finished = { summary ->
                val title = if (summary.stopped) "Terjemahan dijeda" else "Terjemahan selesai"
                val text = "Selesai: ${summary.done} · Error: ${summary.error}"
                postAlertNotification(title, text)
            },
            quotaPaused = { summary ->
                val text = "Batas waktu latar belakang Android 15 tercapai. Progres tersimpan (${summary.done} selesai). Buka aplikasi untuk melanjutkan."
                postAlertNotification("Terjemahan dijeda (kuota Android)", text)
            },
            error = { message, _ ->
                postAlertNotification("Terjemahan berhenti", message)
            },
        )

        override fun updateProgress(done: Long, total: Long, phase: String, etaSec: Long?) {
            inner.updateProgress(done, total, phase, etaSec)
        }

        override fun postFinished(summary: uniffi.rpgtl_core.FfiTranslationSummary) {
            try {
                inner.postFinished(summary)
            } finally {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }

        override fun postQuotaPaused(summary: uniffi.rpgtl_core.FfiTranslationSummary) {
            try {
                inner.postQuotaPaused(summary)
            } finally {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }

        override fun postError(message: String, fatal: Boolean) {
            try {
                inner.postError(message, fatal)
            } finally {
                stopForeground(STOP_FOREGROUND_REMOVE)
                stopSelf()
            }
        }
    }

    private fun buildProgressNotification(
        done: Long,
        total: Long,
        phase: String,
        etaSec: Long?,
    ): Notification {
        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val pauseIntent = PendingIntent.getService(
            this,
            1,
            Intent(this, TranslationService::class.java).apply { action = ACTION_PAUSE },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val pct = if (total > 0L) ((done * 100L) / total).toInt().coerceIn(0, 100) else 0
        val etaText = etaSec?.let { " · ETA ${formatDuration(it)}" } ?: ""
        val content = if (total > 0L) {
            "$done / $total ($pct%)$etaText"
        } else {
            phase.ifBlank { "Menyiapkan batch..." }
        }
        return NotificationCompat.Builder(this, RpgtlApp.CHANNEL_PROGRESS)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle(if (phase.isNotBlank()) "RPG Translator — $phase" else "RPG Translator")
            .setContentText(content)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setProgress(100, pct, total <= 0L)
            .setContentIntent(openIntent)
            .addAction(android.R.drawable.ic_media_pause, "Jeda", pauseIntent)
            .build()
    }

    private fun postAlertNotification(title: String, text: String) {
        val openIntent = PendingIntent.getActivity(
            this,
            2,
            Intent(this, MainActivity::class.java).apply {
                flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notif = NotificationCompat.Builder(this, RpgtlApp.CHANNEL_ALERTS)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setAutoCancel(true)
            .setContentIntent(openIntent)
            .build()
        notifManager.notify(NOTIF_ID_ALERT, notif)
    }

    private fun formatDuration(sec: Long): String {
        val m = sec / 60L
        val s = sec % 60L
        return if (m >= 60L) {
            val h = m / 60L
            "${h}j ${m % 60L}m"
        } else if (m > 0L) {
            "${m}m ${s}d"
        } else {
            "${s}d"
        }
    }

    companion object {
        const val ACTION_START = "id.rpgtl.app.action.START_TRANSLATION"
        const val ACTION_PAUSE = "id.rpgtl.app.action.PAUSE_TRANSLATION"
        private const val WAKE_LOCK_TAG = "rpgtl:translate"
        private const val NOTIF_ID_PROGRESS = 1001
        private const val NOTIF_ID_ALERT = 1002
        private const val MAX_WAKE_LOCK_MS = 6L * 60L * 60L * 1000L
        private const val TIMEOUT_FLUSH_MS = 4_000L

        fun startJob(context: Context, req: TranslationRequest) {
            val app = context.applicationContext as RpgtlApp
            app.coordinator.stageRequest(req)
            val intent = Intent(context, TranslationService::class.java).apply {
                action = ACTION_START
            }
            ContextCompat.startForegroundService(context, intent)
        }

        fun pauseJob(context: Context) {
            val app = context.applicationContext as RpgtlApp
            app.coordinator.pause()
        }
    }
}
