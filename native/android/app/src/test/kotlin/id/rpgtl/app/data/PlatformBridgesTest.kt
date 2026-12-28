package id.rpgtl.app.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.nio.file.Files
import java.security.GeneralSecurityException

class PlatformBridgesTest {

    @Test
    fun safInputSelectorUsesFdWhenSeekable() {
        var closedFd = -1
        val result = SafInputSelector.select(
            isSeekable = { true },
            detachFd = { 42 },
            stageToTemp = { error("Should not stage temp file for seekable FD") },
            fdCloser = { closedFd = it },
        )
        assertTrue(result is StagedInput.Fd)
        val fdInput = result as StagedInput.Fd
        assertEquals(42, fdInput.fd)
        fdInput.close()
        assertEquals(42, closedFd)
    }

    @Test
    fun safInputSelectorFallsBackToTempFileAndCleansUpOnError() {
        val temp = Files.createTempFile("rpgtl-saf-test", ".tmp").toFile()
        temp.writeText("sample")
        val result = SafInputSelector.select(
            isSeekable = { throw IOException("ESPIPE") },
            detachFd = { error("Should not detach non-seekable FD") },
            stageToTemp = { temp },
        )
        assertTrue(result is StagedInput.TempFile)
        try {
            result.use {
                throw IllegalStateException("Simulated consumer failure")
            }
        } catch (_: IllegalStateException) {
            // expected
        }
        assertFalse("Temp file must be deleted in finally/use", temp.exists())
    }

    @Test
    fun keyVaultCryptoRoundTripsAndRecoversOnInvalidatedKey() {
        var iv: String? = null
        var ct: String? = null
        val store = object : KeyVaultStorage {
            override fun get(key: String): String? = null
            override fun put(ivB64: String, ctB64: String) {
                iv = ivB64
                ct = ctB64
            }
            override fun getIv(): String? = iv
            override fun getCt(): String? = ct
            override fun clear() {
                iv = null
                ct = null
            }
        }
        var failDecrypt = false
        val provider = object : CipherProvider {
            override fun encrypt(plain: ByteArray): Pair<ByteArray, ByteArray> =
                byteArrayOf(1, 2, 3, 4) to plain.map { (it.toInt() xor 0x5A).toByte() }.toByteArray()

            override fun decrypt(iv: ByteArray, ciphertext: ByteArray): ByteArray {
                if (failDecrypt) throw GeneralSecurityException("Key permanently invalidated")
                return ciphertext.map { (it.toInt() xor 0x5A).toByte() }.toByteArray()
            }
        }

        val crypto = KeyVaultCrypto(store, provider)
        assertEquals(KeyLoadResult.Empty, crypto.load())

        crypto.save("sk-secret-123")
        assertEquals(KeyLoadResult.Ok("sk-secret-123"), crypto.load())

        failDecrypt = true
        assertEquals(KeyLoadResult.KeyInvalidated, crypto.load())
        assertNull(store.getIv())
        assertNull(store.getCt())
    }

    @Test
    fun backupReminderPolicyFollowsWebRulesAndSnooze() {
        val day = BackupReminderPolicy.DAY_MS
        val never = BackupReminderState()
        assertFalse(BackupReminderPolicy.shouldRemind(never, doneCount = 0, nowMs = 10_000L))
        assertTrue(BackupReminderPolicy.shouldRemind(never, doneCount = 1, nowMs = 10_000L))

        val recent = BackupReminderState(lastBackupAtMs = 1_000L, lastBackupDone = 100)
        assertFalse(BackupReminderPolicy.shouldRemind(recent, doneCount = 149, nowMs = 1_000L + 3 * day))
        assertTrue(BackupReminderPolicy.shouldRemind(recent, doneCount = 150, nowMs = 1_000L + 3 * day))
        assertTrue(BackupReminderPolicy.shouldRemind(recent, doneCount = 1100, nowMs = 2_000L))

        val snoozed = recent.copy(snoozedUntilMs = 1_000L + day)
        assertFalse(BackupReminderPolicy.shouldRemind(snoozed, doneCount = 2000, nowMs = 1_000L + day - 1))
        assertTrue(BackupReminderPolicy.shouldRemind(snoozed, doneCount = 2000, nowMs = 1_000L + day))
    }
}
