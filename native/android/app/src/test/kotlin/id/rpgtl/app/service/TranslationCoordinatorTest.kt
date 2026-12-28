package id.rpgtl.app.service

import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.rpgtl_core.FfiTranslationProgress
import uniffi.rpgtl_core.FfiTranslationSummary
import uniffi.rpgtl_core.ProgressListener
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

class TranslationCoordinatorTest {

    private class FakeSink : NotificationSink {
        val progressUpdates = AtomicInteger(0)
        val finishedCalls = AtomicInteger(0)
        val quotaCalls = AtomicInteger(0)
        val errorCalls = AtomicInteger(0)

        override fun updateProgress(done: Long, total: Long, phase: String, etaSec: Long?) {
            progressUpdates.incrementAndGet()
        }

        override fun postFinished(summary: FfiTranslationSummary) {
            finishedCalls.incrementAndGet()
        }

        override fun postQuotaPaused(summary: FfiTranslationSummary) {
            quotaCalls.incrementAndGet()
        }

        override fun postError(message: String, fatal: Boolean) {
            errorCalls.incrementAndGet()
        }
    }

    @Test
    fun rejectsDuplicateJobWhileRunningAndThrottlesNotifications() = runBlocking {
        val exec = Executors.newSingleThreadExecutor()
        val dispatcher = exec.asCoroutineDispatcher()
        try {
            val started = CountDownLatch(1)
            val gate = CountDownLatch(1)
            var now = 1_000L
            val capturedListener = AtomicReference<ProgressListener?>(null)
            val wakeAcquired = AtomicInteger(0)
            val wakeReleased = AtomicInteger(0)
            val ended = CountDownLatch(1)

            val launcher = object : JobLauncher {
                override fun launch(req: TranslationRequest, listener: ProgressListener): ActiveTranslationHandle {
                    capturedListener.set(listener)
                    started.countDown()
                    return object : ActiveTranslationHandle {
                        override fun pause() {
                            gate.countDown()
                        }

                        override fun awaitFinish(): FfiTranslationSummary {
                            gate.await(2, TimeUnit.SECONDS)
                            return FfiTranslationSummary(10uL, 0uL, 0uL, 20uL, 10uL, stopped = true)
                        }
                    }
                }
            }

            val coordinator = TranslationCoordinator(
                launcher = launcher,
                ioDispatcher = dispatcher,
                clockMs = { now },
                notifThrottleMs = 1_000L,
                onAcquireWakeLock = { wakeAcquired.incrementAndGet() },
                onReleaseWakeLock = { wakeReleased.incrementAndGet() },
                onJobEnded = { ended.countDown() },
            )
            val sink = FakeSink()
            val req = TranslationRequest(projectId = "p1", apiKey = "sk-test")

            assertTrue(coordinator.start(req, sink))
            assertFalse("Second concurrent job must be rejected", coordinator.start(req, sink))
            assertTrue(started.await(2, TimeUnit.SECONDS))

            val l = capturedListener.get()!!
            val mkProgress = { d: ULong ->
                FfiTranslationProgress(
                    done = d,
                    total = 10uL,
                    elapsedSec = 1uL,
                    etaSec = 5uL,
                    activeBatches = 1u,
                    tokensIn = 10uL,
                    tokensOut = 5uL,
                    phase = "menerjemahkan",
                    waitMsg = "",
                    thinkingWarn = false,
                    batches = emptyList(),
                )
            }
            l.onProgress(mkProgress(1uL))
            now += 200L
            l.onProgress(mkProgress(2uL))
            now += 900L
            l.onProgress(mkProgress(3uL))
            assertEquals("Notification updates must throttle to <= 1/sec", 2, sink.progressUpdates.get())

            coordinator.pause()
            assertTrue(ended.await(2, TimeUnit.SECONDS))
            assertEquals(1, wakeAcquired.get())
            assertEquals(1, wakeReleased.get())
            assertTrue(coordinator.state.value is JobUiState.Finished)
            assertTrue((coordinator.state.value as JobUiState.Finished).summary.stopped)
            assertEquals(1, sink.finishedCalls.get())
        } finally {
            exec.shutdownNow()
        }
    }

    @Test
    fun android15TimeoutPausesTransitionsToQuotaPausedAndReleasesWakeLock() = runBlocking {
        val exec = Executors.newSingleThreadExecutor()
        val dispatcher = exec.asCoroutineDispatcher()
        try {
            val started = CountDownLatch(1)
            val gate = CountDownLatch(1)
            val paused = AtomicBoolean(false)
            val released = AtomicBoolean(false)

            val launcher = object : JobLauncher {
                override fun launch(req: TranslationRequest, listener: ProgressListener): ActiveTranslationHandle {
                    started.countDown()
                    return object : ActiveTranslationHandle {
                        override fun pause() {
                            paused.set(true)
                            gate.countDown()
                        }

                        override fun awaitFinish(): FfiTranslationSummary {
                            gate.await(2, TimeUnit.SECONDS)
                            return FfiTranslationSummary(5uL, 0uL, 0uL, 10uL, 5uL, stopped = true)
                        }
                    }
                }
            }

            val coordinator = TranslationCoordinator(
                launcher = launcher,
                ioDispatcher = dispatcher,
                onReleaseWakeLock = { released.set(true) },
            )
            val sink = FakeSink()
            assertTrue(coordinator.start(TranslationRequest("p1", "sk-test"), sink))
            assertTrue(started.await(2, TimeUnit.SECONDS))

            coordinator.handleAndroid15Timeout()

            assertTrue(paused.get())
            assertTrue(released.get())
            assertEquals(1, sink.quotaCalls.get())
            assertTrue(coordinator.state.value is JobUiState.QuotaPaused)
        } finally {
            exec.shutdownNow()
        }
    }

    @Test
    fun safeNotificationSinkSwallowsSecurityException() {
        val sink = SafeNotificationSink(
            update = { _, _, _, _ -> throw SecurityException("POST_NOTIFICATIONS denied") },
            finished = { throw SecurityException("denied") },
            quotaPaused = { throw SecurityException("denied") },
            error = { _, _ -> throw SecurityException("denied") },
        )
        val sum = FfiTranslationSummary(1uL, 0uL, 0uL, 2uL, 1uL, stopped = false)
        sink.updateProgress(1, 2, "run", null)
        sink.postFinished(sum)
        sink.postQuotaPaused(sum)
        sink.postError("err", true)
    }

    @Test
    fun securityExceptionStillReleasesWakeLockAndCallsOnJobEnded() {
        val exec = Executors.newSingleThreadExecutor()
        val dispatcher = exec.asCoroutineDispatcher()
        try {
            val released = AtomicBoolean(false)
            val ended = CountDownLatch(1)
            val launcher = object : JobLauncher {
                override fun launch(req: TranslationRequest, listener: ProgressListener): ActiveTranslationHandle =
                    object : ActiveTranslationHandle {
                        override fun pause() {}
                        override fun awaitFinish(): FfiTranslationSummary =
                            FfiTranslationSummary(1uL, 0uL, 0uL, 2uL, 1uL, stopped = false)
                    }
            }
            val coordinator = TranslationCoordinator(
                launcher = launcher,
                ioDispatcher = dispatcher,
                onReleaseWakeLock = { released.set(true) },
                onJobEnded = { ended.countDown() },
            )
            val throwingSink = SafeNotificationSink(
                update = { _, _, _, _ -> throw SecurityException("denied") },
                finished = { throw SecurityException("denied") },
                quotaPaused = { throw SecurityException("denied") },
                error = { _, _ -> throw SecurityException("denied") },
            )
            assertTrue(coordinator.start(TranslationRequest("p1", "sk-test"), throwingSink))
            assertTrue(ended.await(2, TimeUnit.SECONDS))
            assertTrue(released.get())
            assertTrue(coordinator.state.value is JobUiState.Finished)
        } finally {
            exec.shutdownNow()
        }
    }
}
