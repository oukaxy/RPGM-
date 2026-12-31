package id.rpgtl.app.data

import android.content.Context
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import uniffi.rpgtl_core.ImportSessionHandle
import java.io.Closeable
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.util.UUID

sealed class StagedInput : Closeable {
    class Fd(
        val fd: Int,
        private val closer: (Int) -> Unit = { raw ->
            runCatching { ParcelFileDescriptor.adoptFd(raw).close() }
        },
    ) : StagedInput() {
        private var transferred = false

        fun markTransferred() {
            transferred = true
        }

        override fun close() {
            if (!transferred) {
                transferred = true
                closer(fd)
            }
        }
    }

    class TempFile(val file: File) : StagedInput() {
        override fun close() {
            runCatching {
                if (file.exists()) file.delete()
            }
        }
    }
}

object SafInputSelector {
    fun select(
        isSeekable: () -> Boolean,
        detachFd: () -> Int,
        stageToTemp: () -> File,
        fdCloser: (Int) -> Unit = { raw ->
            runCatching { ParcelFileDescriptor.adoptFd(raw).close() }
        },
    ): StagedInput {
        val seekable = try {
            isSeekable()
        } catch (_: IOException) {
            false
        }
        return if (seekable) {
            StagedInput.Fd(detachFd(), fdCloser)
        } else {
            StagedInput.TempFile(stageToTemp())
        }
    }
}

class SafHelper(
    private val context: Context,
    private val cacheRoot: File = File(context.cacheDir, "saf-work").apply { mkdirs() },
) {
    private val resolver = context.contentResolver

    private fun ensureCacheRoot(): File = cacheRoot.apply { mkdirs() }

    fun createExportTempFile(fileName: String): File {
        val dir = File(context.cacheDir, "exports").apply { mkdirs() }
        val safeName = fileName.replace(INVALID_FILE_CHARS_RE, "_")
        return File(dir, safeName)
    }

    fun createRestoreTempFile(): File =
        File(ensureCacheRoot(), "restore-stage-${System.currentTimeMillis()}-${UUID.randomUUID()}.zip")

    fun copyUriToTempFile(uri: Uri, dst: File) {
        try {
            val input = resolver.openInputStream(uri)
                ?: throw IOException("Tidak dapat membuka file cadangan")
            input.use { src ->
                dst.outputStream().use { out ->
                    src.copyTo(out, bufferSize = IO_BUFFER_BYTES)
                }
            }
        } catch (t: Throwable) {
            runCatching { if (dst.exists()) dst.delete() }
            throw t
        }
    }

    fun cleanStaleTempFiles() {
        runCatching {
            File(context.cacheDir, "exports").listFiles()?.forEach { f ->
                runCatching { f.delete() }
            }
        }
        runCatching {
            cacheRoot.listFiles()?.forEach { f ->
                runCatching { f.delete() }
            }
        }
        runCatching {
            context.cacheDir.listFiles { f ->
                f.isFile && f.name.startsWith("restore-stage-") && f.name.endsWith(".zip")
            }?.forEach { f ->
                runCatching { f.delete() }
            }
        }
    }

    fun addTempFileToSession(session: ImportSessionHandle, name: String, file: File) {
        val pfd = ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        var transferred = false
        try {
            val rawFd = pfd.detachFd()
            transferred = true
            session.addFileFd(name, rawFd)
        } finally {
            if (!transferred) {
                runCatching { pfd.close() }
            }
        }
    }

    fun openSeekableOrStage(uri: Uri): StagedInput {
        val pfd = resolver.openFileDescriptor(uri, "r")
            ?: throw IOException("Tidak dapat membuka file yang dipilih")
        var detached = false
        return try {
            SafInputSelector.select(
                isSeekable = {
                    try {
                        Os.lseek(pfd.fileDescriptor, 0L, OsConstants.SEEK_CUR)
                        true
                    } catch (_: ErrnoException) {
                        // ESPIPE or other non-seekable FD: fall back to temp copy
                        false
                    }
                },
                detachFd = {
                    detached = true
                    pfd.detachFd()
                },
                stageToTemp = {
                    val tmp = File(ensureCacheRoot(), "saf-in-${UUID.randomUUID()}.tmp")
                    try {
                        FileInputStream(pfd.fileDescriptor).use { input ->
                            tmp.outputStream().use { output ->
                                input.copyTo(output, bufferSize = IO_BUFFER_BYTES)
                            }
                        }
                        tmp
                    } catch (t: Throwable) {
                        runCatching { tmp.delete() }
                        throw t
                    }
                },
            )
        } finally {
            if (!detached) {
                runCatching { pfd.close() }
            }
        }
    }

    fun copyTempFileToUri(src: File, dstUri: Uri) {
        try {
            val out = resolver.openOutputStream(dstUri, "wt")
                ?: throw IOException("Tidak dapat menulis ke lokasi tujuan")
            out.use { output ->
                src.inputStream().use { input ->
                    input.copyTo(output, bufferSize = IO_BUFFER_BYTES)
                }
            }
        } finally {
            runCatching {
                if (src.exists()) src.delete()
            }
        }
    }

    fun importFolderToSession(
        treeUri: Uri,
        session: ImportSessionHandle,
        onProgress: (message: String, current: Int, total: Int) -> Unit,
    ) {
        val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
        val rootName = queryDisplayName(treeUri, rootDocId)?.trim().orEmpty()
        val initialPrefix = if (rootName.lowercase() in ALLOWED_DIRS) rootName else ""
        val targets = mutableListOf<Pair<String, Uri>>()
        collectDataFiles(treeUri, rootDocId, initialPrefix, targets)

        val total = targets.size.coerceAtLeast(1)
        var lastEmitMs = 0L
        targets.forEachIndexed { idx, (relPath, docUri) ->
            val now = System.currentTimeMillis()
            if (idx == 0 || idx == targets.lastIndex || (now - lastEmitMs) >= PROGRESS_THROTTLE_MS) {
                lastEmitMs = now
                onProgress("Membaca $relPath", idx + 1, total)
            }
            openSeekableOrStage(docUri).use { staged ->
                when (staged) {
                    is StagedInput.Fd -> {
                        staged.markTransferred()
                        session.addFileFd(relPath, staged.fd)
                    }
                    is StagedInput.TempFile -> {
                        addTempFileToSession(session, relPath, staged.file)
                    }
                }
            }
        }
    }

    fun queryFileName(uri: Uri): String {
        val projection = arrayOf(android.provider.OpenableColumns.DISPLAY_NAME)
        val found = runCatching {
            resolver.query(uri, projection, null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
        }.getOrNull()?.trim()
        if (!found.isNullOrEmpty()) return found
        return uri.lastPathSegment?.substringAfterLast('/')?.takeIf { it.isNotBlank() } ?: "bahasa.json"
    }

    private fun queryDisplayName(treeUri: Uri, docId: String): String? {
        val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
        val projection = arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
        return runCatching {
            resolver.query(docUri, projection, null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
        }.getOrNull()
    }

    private fun collectDataFiles(
        treeUri: Uri,
        parentDocId: String,
        prefix: String,
        out: MutableList<Pair<String, Uri>>,
    ) {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        resolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
            val idIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val nameIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            val mimeIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE)
            while (cursor.moveToNext()) {
                val docId = cursor.getString(idIdx)
                val name = cursor.getString(nameIdx) ?: continue
                val mime = cursor.getString(mimeIdx) ?: ""
                val rel = if (prefix.isEmpty()) name else "$prefix/$name"
                val low = name.lowercase()
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    // Only traverse directories that can contain RPG Maker data or plugins.js
                    if (low in ALLOWED_DIRS) {
                        collectDataFiles(treeUri, docId, rel, out)
                    }
                } else if (isRelevantFile(rel.lowercase())) {
                    val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
                    out.add(rel to docUri)
                }
            }
        }
    }

    private fun isRelevantFile(relLower: String): Boolean {
        if (relLower.endsWith(".json") || relLower.endsWith(".rvdata2")) return true
        return relLower.endsWith("js/plugins.js") ||
            relLower.endsWith("js/rmmz_core.js") ||
            relLower.endsWith("js/rpg_core.js")
    }

    companion object {
        private val ALLOWED_DIRS = setOf("www", "data", "js")
        private val INVALID_FILE_CHARS_RE = Regex("""[\\/:*?"<>|]""")
        private const val IO_BUFFER_BYTES = 64 * 1024
        private const val PROGRESS_THROTTLE_MS = 100L
    }
}
