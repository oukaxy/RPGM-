package id.rpgtl.app

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.os.Build
import kotlinx.coroutines.flow.MutableStateFlow
import uniffi.rpgtl_core.RpgtlEngine
import uniffi.rpgtl_core.RpgtlException
import java.io.File

class RpgtlApp : Application() {

    lateinit var engine: RpgtlEngine
        private set

    val apiKeyFlow = MutableStateFlow("")
    val keyWarningFlow = MutableStateFlow<String?>(null)

    override fun onCreate() {
        super.onCreate()
        createNotificationChannels()

        val dbFile = File(filesDir, "rpgtl.db")
        val workCache = File(cacheDir, "rpgtl-work").apply { mkdirs() }
        engine = RpgtlEngine(dbFile.absolutePath, workCache.absolutePath)
    }

    private fun createNotificationChannels() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val nm = getSystemService(NotificationManager::class.java) ?: return
        val progressChannel = NotificationChannel(
            CHANNEL_PROGRESS,
            getString(R.string.channel_progress_name),
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = getString(R.string.channel_progress_desc)
            setShowBadge(false)
        }
        val alertsChannel = NotificationChannel(
            CHANNEL_ALERTS,
            getString(R.string.channel_alerts_name),
            NotificationManager.IMPORTANCE_DEFAULT,
        ).apply {
            description = getString(R.string.channel_alerts_desc)
        }
        nm.createNotificationChannel(progressChannel)
        nm.createNotificationChannel(alertsChannel)
    }

    companion object {
        const val CHANNEL_PROGRESS = "translation_progress"
        const val CHANNEL_ALERTS = "translation_alerts"
    }
}

fun Throwable.userMessage(): String = when (this) {
    is RpgtlException.Io -> v1
    is RpgtlException.Db -> v1
    is RpgtlException.InvalidInput -> v1
    is RpgtlException.InvalidRegex -> "Regex tidak valid: $v1"
    is RpgtlException.Zip -> v1
    is RpgtlException.Rgss3a -> v1
    is RpgtlException.Marshal -> v1
    is RpgtlException.DiffGuard -> v1
    is RpgtlException.Backup -> v1
    is RpgtlException.UnsupportedBackup -> v1
    is RpgtlException.LlmFatal -> v1
    is RpgtlException.LlmTransient -> v1
    is RpgtlException.Cancelled -> "Dibatalkan"
    else -> message ?: this::class.simpleName ?: "Terjadi kesalahan"
}
