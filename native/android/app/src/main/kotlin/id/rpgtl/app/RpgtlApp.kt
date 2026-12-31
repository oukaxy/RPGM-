package id.rpgtl.app

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import id.rpgtl.app.data.KeyLoadResult
import id.rpgtl.app.data.KeyVault
import id.rpgtl.app.data.PrefsStore
import id.rpgtl.app.data.SafHelper
import id.rpgtl.app.service.AndroidTextMeasurer
import id.rpgtl.app.service.EngineJobLauncher
import id.rpgtl.app.service.TranslationCoordinator
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.rpgtl_core.RpgtlEngine
import uniffi.rpgtl_core.RpgtlException
import java.io.File

class RpgtlApp : Application() {

    private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    lateinit var engine: RpgtlEngine
        private set
    lateinit var keyVault: KeyVault
        private set
    lateinit var prefsStore: PrefsStore
        private set
    lateinit var safHelper: SafHelper
        private set
    lateinit var textMeasurer: AndroidTextMeasurer
        private set
    lateinit var coordinator: TranslationCoordinator
        private set

    private val _isReadyFlow = MutableStateFlow(false)
    val isReadyFlow = _isReadyFlow.asStateFlow()
    private val _initErrorFlow = MutableStateFlow<String?>(null)
    val initErrorFlow = _initErrorFlow.asStateFlow()

    val apiKeyFlow = MutableStateFlow("")
    val keyWarningFlow = MutableStateFlow<String?>(null)
    val activeProjectIdFlow = MutableStateFlow<String?>(null)

    @Volatile
    private var wakeLockAcquireHook: (() -> Unit)? = null
    @Volatile
    private var wakeLockReleaseHook: (() -> Unit)? = null

    fun bindServiceWakeLock(acquire: () -> Unit, release: () -> Unit) {
        wakeLockAcquireHook = acquire
        wakeLockReleaseHook = release
    }

    fun unbindServiceWakeLock() {
        wakeLockAcquireHook = null
        wakeLockReleaseHook = null
    }

    fun ensureNotificationChannels() {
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

    override fun onCreate() {
        super.onCreate()
        keyVault = KeyVault(this)
        prefsStore = PrefsStore(this)
        safHelper = SafHelper(this)
        textMeasurer = AndroidTextMeasurer()

        appScope.launch {
            runCatching {
                val dbFile = File(filesDir, "rpgtl.db")
                val workCache = File(cacheDir, "rpgtl-work").apply { mkdirs() }
                val eng = RpgtlEngine(dbFile.absolutePath, workCache.absolutePath)
                engine = eng
                coordinator = TranslationCoordinator(
                    launcher = EngineJobLauncher(eng, textMeasurer),
                    notifDispatcher = Dispatchers.IO,
                    onAcquireWakeLock = { wakeLockAcquireHook?.invoke() },
                    onReleaseWakeLock = { wakeLockReleaseHook?.invoke() },
                )

                if (prefsStore.rememberKey) {
                    when (val res = keyVault.load()) {
                        is KeyLoadResult.Ok -> apiKeyFlow.value = res.key
                        KeyLoadResult.Empty -> {}
                        KeyLoadResult.KeyInvalidated -> {
                            apiKeyFlow.value = ""
                            keyWarningFlow.value =
                                "Kunci enkripsi perangkat berubah. Silakan masukkan ulang API key di Pengaturan."
                        }
                    }
                }

                activeProjectIdFlow.value = runCatching { eng.currentProjectId() }.getOrNull()
                _isReadyFlow.value = true

                // Sweep orphaned export/staging files after readiness so UI isn't delayed.
                safHelper.cleanStaleTempFiles()
            }.onFailure { t ->
                _initErrorFlow.value = t.userMessage()
            }
        }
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
