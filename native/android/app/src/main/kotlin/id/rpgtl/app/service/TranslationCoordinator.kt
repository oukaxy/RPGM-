package id.rpgtl.app.service

import id.rpgtl.app.userMessage
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import uniffi.rpgtl_core.FfiBatchProgress
import uniffi.rpgtl_core.FfiEntryFilter
import uniffi.rpgtl_core.FfiTranslationProgress
import uniffi.rpgtl_core.FfiTranslationSummary
import uniffi.rpgtl_core.ProgressListener
import uniffi.rpgtl_core.RpgtlEngine
import uniffi.rpgtl_core.TextMeasurer

data class TranslationRequest(
    val projectId: String,
    val apiKey: String,
    val cats: List<String>? = null,
    val filter: FfiEntryFilter? = null,
)

private data class NotifSnapshot(
    val done: Long,
    val total: Long,
    val phase: String,
    val etaSec: Long?,
)

sealed interface JobUiState {
    data object Idle : JobUiState

    data class Running(
        val projectId: String,
        val done: Long = 0,
        val total: Long = 0,
        val activeBatches: Int = 0,
        val elapsedSec: Long = 0,
        val etaSec: Long? = null,
        val tokensIn: Long = 0,
        val tokensOut: Long = 0,
        val phase: String = "",
        val waitMsg: String = "",
        val thinkingWarn: Boolean = false,
        val batches: List<FfiBatchProgress> = emptyList(),
    ) : JobUiState

    data class Pausing(val projectId: String) : JobUiState

    data class Finished(
        val projectId: String,
        val summary: FfiTranslationSummary,
    ) : JobUiState

    data class QuotaPaused(
        val projectId: String,
        val summary: FfiTranslationSummary,
    ) : JobUiState

    data class Failed(
        val projectId: String,
        val message: String,
        val fatal: Boolean,
    ) : JobUiState
}

interface ActiveTranslationHandle {
    fun pause()
    fun awaitFinish(): FfiTranslationSummary
}

interface JobLauncher {
    fun launch(req: TranslationRequest, listener: ProgressListener): ActiveTranslationHandle
}

interface NotificationSink {
    fun updateProgress(done: Long, total: Long, phase: String, etaSec: Long?)
    fun postFinished(summary: FfiTranslationSummary)
    fun postQuotaPaused(summary: FfiTranslationSummary)
    fun postError(message: String, fatal: Boolean)
}

class SafeNotificationSink(
    private val update: (done: Long, total: Long, phase: String, etaSec: Long?) -> Unit,
    private val finished: (FfiTranslationSummary) -> Unit,
    private val quotaPaused: (FfiTranslationSummary) -> Unit,
    private val error: (String, Boolean) -> Unit,
) : NotificationSink {
    override fun updateProgress(done: Long, total: Long, phase: String, etaSec: Long?) {
        try {
            update(done, total, phase, etaSec)
        } catch (_: SecurityException) {
            // POST_NOTIFICATIONS denied on Android 13+
        }
    }

    override fun postFinished(summary: FfiTranslationSummary) {
        try {
            finished(summary)
        } catch (_: SecurityException) {
            // POST_NOTIFICATIONS denied on Android 13+
        }
    }

    override fun postQuotaPaused(summary: FfiTranslationSummary) {
        try {
            quotaPaused(summary)
        } catch (_: SecurityException) {
            // POST_NOTIFICATIONS denied on Android 13+
        }
    }

    override fun postError(message: String, fatal: Boolean) {
        try {
            error(message, fatal)
        } catch (_: SecurityException) {
            // POST_NOTIFICATIONS denied on Android 13+
        }
    }
}

class EngineJobLauncher(
    private val engine: RpgtlEngine,
    private val measurer: TextMeasurer,
) : JobLauncher {
    override fun launch(req: TranslationRequest, listener: ProgressListener): ActiveTranslationHandle {
        val handle = if (req.filter != null) {
            engine.startTranslationFiltered(req.projectId, req.apiKey, req.filter, listener, measurer)
        } else {
            engine.startTranslation(req.projectId, req.apiKey, req.cats, listener, measurer)
        }
        return object : ActiveTranslationHandle {
            override fun pause() = handle.pause()
            override fun awaitFinish(): FfiTranslationSummary = handle.awaitFinish()
        }
    }
}

class TranslationCoordinator(
    private val launcher: JobLauncher,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val notifDispatcher: CoroutineDispatcher? = null,
    private val clockMs: () -> Long = { System.currentTimeMillis() },
    private val notifThrottleMs: Long = 1_000L,
    private val onAcquireWakeLock: () -> Unit = {},
    private val onReleaseWakeLock: () -> Unit = {},
    private val onJobEnded: () -> Unit = {},
) {
    private val scope = CoroutineScope(SupervisorJob() + ioDispatcher)
    private val notifScope = notifDispatcher?.let { CoroutineScope(SupervisorJob() + it) }
    private val lock = Any()
    private val _state = MutableStateFlow<JobUiState>(JobUiState.Idle)
    val state: StateFlow<JobUiState> = _state.asStateFlow()

    private val _runningProjectIdFlow = MutableStateFlow<String?>(null)
    val runningProjectIdFlow: StateFlow<String?> = _runningProjectIdFlow.asStateFlow()

    private val _isRunningFlow = MutableStateFlow(false)
    val isRunningFlow: StateFlow<Boolean> = _isRunningFlow.asStateFlow()

    private val _terminalEventFlow = MutableStateFlow(0L)
    val terminalEventFlow: StateFlow<Long> = _terminalEventFlow.asStateFlow()

    private var pendingRequest: TranslationRequest? = null
    private var activeHandle: ActiveTranslationHandle? = null
    private var activeJob: Job? = null
    private var activeSink: NotificationSink? = null
    private var currentProjectId: String? = null
    private var timeoutRequested = false
    private var lastNotifAtMs = 0L
    private var lastNotifSnapshot: NotifSnapshot? = null

    private fun setState(next: JobUiState) {
        _state.value = next
        val rpid = when (next) {
            is JobUiState.Running -> next.projectId
            is JobUiState.Pausing -> next.projectId
            else -> null
        }
        _runningProjectIdFlow.value = rpid
        _isRunningFlow.value = rpid != null
        if (next is JobUiState.Finished || next is JobUiState.QuotaPaused || next is JobUiState.Failed) {
            _terminalEventFlow.value = _terminalEventFlow.value + 1L
        }
    }

    fun stageRequest(req: TranslationRequest) {
        synchronized(lock) {
            pendingRequest = req
        }
    }

    fun consumePendingRequest(): TranslationRequest? = synchronized(lock) {
        val req = pendingRequest
        pendingRequest = null
        req
    }

    fun runningProjectId(): String? = _runningProjectIdFlow.value

    fun isRunning(projectId: String? = null): Boolean {
        val active = runningProjectId() ?: return false
        return projectId == null || active == projectId
    }

    fun start(req: TranslationRequest, sink: NotificationSink): Boolean {
        synchronized(lock) {
            if (_state.value is JobUiState.Running || _state.value is JobUiState.Pausing) {
                return false
            }
            timeoutRequested = false
            lastNotifAtMs = 0L
            lastNotifSnapshot = null
            currentProjectId = req.projectId
            activeSink = sink
            setState(JobUiState.Running(projectId = req.projectId))
        }

        onAcquireWakeLock()

        val notifChannel: Channel<NotifSnapshot>? = if (notifScope != null) {
            Channel(Channel.CONFLATED)
        } else {
            null
        }
        val notifJob: Job? = if (notifScope != null && notifChannel != null) {
            notifScope.launch {
                for (snap in notifChannel) {
                    sink.updateProgress(snap.done, snap.total, snap.phase, snap.etaSec)
                }
            }
        } else {
            null
        }

        val listener = object : ProgressListener {
            override fun onProgress(p: FfiTranslationProgress) {
                val running = JobUiState.Running(
                    projectId = req.projectId,
                    done = p.done.toLong(),
                    total = p.total.toLong(),
                    activeBatches = p.activeBatches.toInt(),
                    elapsedSec = p.elapsedSec.toLong(),
                    etaSec = p.etaSec?.toLong(),
                    tokensIn = p.tokensIn.toLong(),
                    tokensOut = p.tokensOut.toLong(),
                    phase = p.phase,
                    waitMsg = p.waitMsg,
                    thinkingWarn = p.thinkingWarn,
                    batches = emptyList(),
                )
                val snap = NotifSnapshot(running.done, running.total, running.phase, running.etaSec)
                val shouldNotify = synchronized(lock) {
                    if (_state.value !is JobUiState.Pausing) {
                        setState(running)
                    }
                    if (snap == lastNotifSnapshot) {
                        false
                    } else {
                        val now = clockMs()
                        val finishedAll = p.total > 0uL && p.done >= p.total
                        if (finishedAll || lastNotifAtMs == 0L || (now - lastNotifAtMs) >= notifThrottleMs) {
                            lastNotifAtMs = now
                            lastNotifSnapshot = snap
                            true
                        } else {
                            false
                        }
                    }
                }
                if (shouldNotify) {
                    if (notifChannel != null) {
                        notifChannel.trySend(snap)
                    } else {
                        sink.updateProgress(snap.done, snap.total, snap.phase, snap.etaSec)
                    }
                }
            }

            override fun onComplete(summary: FfiTranslationSummary) {
                // Final transition happens after awaitFinish() so SQLite flush is guaranteed complete.
            }

            override fun onError(message: String, fatal: Boolean) {
                // Final failure transition happens after awaitFinish() finishes unwinding.
            }
        }

        val job = scope.launch {
            var finalSummary: FfiTranslationSummary? = null
            var failure: Throwable? = null
            try {
                val handle = launcher.launch(req, listener)
                synchronized(lock) {
                    activeHandle = handle
                    if (_state.value is JobUiState.Pausing || timeoutRequested) {
                        handle.pause()
                    }
                }
                finalSummary = handle.awaitFinish()
            } catch (t: Throwable) {
                failure = t
            } finally {
                notifChannel?.close()
                notifJob?.cancelAndJoin()
                val wasTimeout: Boolean
                val sinkRef: NotificationSink?
                synchronized(lock) {
                    wasTimeout = timeoutRequested
                    sinkRef = activeSink
                    activeHandle = null
                    activeSink = null
                    activeJob = null
                    currentProjectId = null
                    timeoutRequested = false
                }

                try {
                    if (wasTimeout) {
                        val summary = finalSummary ?: FfiTranslationSummary(
                            done = 0uL,
                            error = 0uL,
                            cached = 0uL,
                            tokensIn = 0uL,
                            tokensOut = 0uL,
                            stopped = true,
                        )
                        setState(JobUiState.QuotaPaused(req.projectId, summary))
                        sinkRef?.postQuotaPaused(summary)
                    } else if (failure != null) {
                        val msg = failure.userMessage()
                        val fatal = failure !is uniffi.rpgtl_core.RpgtlException.LlmTransient
                        setState(JobUiState.Failed(req.projectId, msg, fatal))
                        sinkRef?.postError(msg, fatal)
                    } else if (finalSummary != null) {
                        setState(JobUiState.Finished(req.projectId, finalSummary))
                        sinkRef?.postFinished(finalSummary)
                    }
                } finally {
                    onReleaseWakeLock()
                    onJobEnded()
                }
            }
        }

        synchronized(lock) {
            activeJob = job
        }
        return true
    }

    fun pause() {
        val handle: ActiveTranslationHandle?
        synchronized(lock) {
            val pid = currentProjectId ?: return
            if (_state.value is JobUiState.Running) {
                setState(JobUiState.Pausing(pid))
            }
            handle = activeHandle
        }
        handle?.pause()
    }

    suspend fun handleAndroid15Timeout() {
        val jobToJoin: Job?
        val pid: String?
        val handle: ActiveTranslationHandle?
        synchronized(lock) {
            timeoutRequested = true
            pid = currentProjectId
            if (pid != null && _state.value is JobUiState.Running) {
                setState(JobUiState.Pausing(pid))
            }
            handle = activeHandle
            jobToJoin = activeJob
        }
        handle?.pause()
        jobToJoin?.join()
        if (pid != null && _state.value !is JobUiState.QuotaPaused) {
            val fallback = FfiTranslationSummary(0uL, 0uL, 0uL, 0uL, 0uL, stopped = true)
            setState(JobUiState.QuotaPaused(pid, fallback))
        }
    }

    fun clearTerminalState() {
        synchronized(lock) {
            if (_state.value !is JobUiState.Running && _state.value !is JobUiState.Pausing) {
                setState(JobUiState.Idle)
            }
        }
    }
}
