package id.rpgtl.app.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.nio.charset.StandardCharsets
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

sealed interface KeyLoadResult {
    data class Ok(val key: String) : KeyLoadResult
    data object Empty : KeyLoadResult
    data object KeyInvalidated : KeyLoadResult
}

interface KeyVaultStorage {
    fun get(key: String): String?
    fun put(ivB64: String, ctB64: String)
    fun getIv(): String?
    fun getCt(): String?
    fun clear()
}

interface CipherProvider {
    fun encrypt(plain: ByteArray): Pair<ByteArray, ByteArray>
    fun decrypt(iv: ByteArray, ciphertext: ByteArray): ByteArray
}

class KeyVaultCrypto(
    private val storage: KeyVaultStorage,
    private val cipherProvider: CipherProvider,
) {
    fun save(apiKey: String) {
        val trimmed = apiKey.trim()
        if (trimmed.isEmpty()) {
            storage.clear()
            return
        }
        val (iv, ct) = cipherProvider.encrypt(trimmed.toByteArray(StandardCharsets.UTF_8))
        val enc = Base64.getEncoder()
        storage.put(enc.encodeToString(iv), enc.encodeToString(ct))
    }

    fun load(): KeyLoadResult {
        val ivB64 = storage.getIv()
        val ctB64 = storage.getCt()
        if (ivB64.isNullOrEmpty() || ctB64.isNullOrEmpty()) {
            return KeyLoadResult.Empty
        }
        return try {
            val dec = Base64.getDecoder()
            val plain = cipherProvider.decrypt(dec.decode(ivB64), dec.decode(ctB64))
            val text = String(plain, StandardCharsets.UTF_8)
            if (text.isBlank()) KeyLoadResult.Empty else KeyLoadResult.Ok(text)
        } catch (_: GeneralSecurityException) {
            storage.clear()
            KeyLoadResult.KeyInvalidated
        } catch (_: IllegalArgumentException) {
            storage.clear()
            KeyLoadResult.KeyInvalidated
        }
    }

    fun clear() {
        storage.clear()
    }
}

class KeyVault(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    private val storage = object : KeyVaultStorage {
        override fun get(key: String): String? = prefs.getString(key, null)
        override fun put(ivB64: String, ctB64: String) {
            prefs.edit()
                .putString(KEY_IV, ivB64)
                .putString(KEY_CT, ctB64)
                .apply()
        }

        override fun getIv(): String? = prefs.getString(KEY_IV, null)
        override fun getCt(): String? = prefs.getString(KEY_CT, null)
        override fun clear() {
            prefs.edit().clear().apply()
        }
    }

    private val cipherProvider = object : CipherProvider {
        override fun encrypt(plain: ByteArray): Pair<ByteArray, ByteArray> {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
            val ct = cipher.doFinal(plain)
            return cipher.iv to ct
        }

        override fun decrypt(iv: ByteArray, ciphertext: ByteArray): ByteArray {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            val spec = GCMParameterSpec(GCM_TAG_BITS, iv)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), spec)
            return cipher.doFinal(ciphertext)
        }
    }

    private val crypto = KeyVaultCrypto(storage, cipherProvider)

    fun load(): KeyLoadResult = crypto.load()

    fun save(apiKey: String) {
        try {
            crypto.save(apiKey)
        } catch (_: GeneralSecurityException) {
            resetKeystoreEntry()
            crypto.save(apiKey)
        }
    }

    fun clear() = crypto.clear()

    private val keyLock = Any()
    @Volatile
    private var cachedKey: SecretKey? = null

    private fun getOrCreateKey(): SecretKey {
        cachedKey?.let { return it }
        synchronized(keyLock) {
            cachedKey?.let { return it }
            val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
            val existing = ks.getKey(KEY_ALIAS, null)
            if (existing is SecretKey) {
                cachedKey = existing
                return existing
            }

            val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE_PROVIDER)
            val spec = KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
            gen.init(spec)
            val created = gen.generateKey()
            cachedKey = created
            return created
        }
    }

    private fun resetKeystoreEntry() {
        synchronized(keyLock) {
            cachedKey = null
            runCatching {
                val ks = KeyStore.getInstance(KEYSTORE_PROVIDER).apply { load(null) }
                if (ks.containsAlias(KEY_ALIAS)) {
                    ks.deleteEntry(KEY_ALIAS)
                }
            }
        }
        storage.clear()
    }

    companion object {
        private const val PREFS_NAME = "rpgtl_keyvault"
        private const val KEY_IV = "iv"
        private const val KEY_CT = "ct"
        private const val KEY_ALIAS = "rpgtl_api_key_v1"
        private const val KEYSTORE_PROVIDER = "AndroidKeyStore"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_TAG_BITS = 128
    }
}
