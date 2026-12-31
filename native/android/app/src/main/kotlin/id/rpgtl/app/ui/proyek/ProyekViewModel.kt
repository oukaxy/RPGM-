package id.rpgtl.app.ui.proyek

import android.app.Application
import android.net.Uri
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.data.StagedInput
import id.rpgtl.app.userMessage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.rpgtl_core.FfiProjectDetail
import uniffi.rpgtl_core.FfiProjectSummary
import uniffi.rpgtl_core.FfiRestorePreview
import uniffi.rpgtl_core.ImportProgressListener
import java.io.File

data class ProyekUiState(
    val projects: List<FfiProjectSummary> = emptyList(),
    val activeDetail: FfiProjectDetail? = null,
    val srcLang: String = "auto",
    val allowText: String = "",
    val busy: Boolean = false,
    val progressMsg: String = "",
    val progressCur: Int = 0,
    val progressTotal: Int = 0,
    val message: String? = null,
    val error: String? = null,
    val restorePreview: FfiRestorePreview? = null,
    val pendingRestoreFile: File? = null,
)

class ProyekViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as RpgtlApp
    private val _state = MutableStateFlow(ProyekUiState())
    val state: StateFlow<ProyekUiState> = _state.asStateFlow()

    val runningProjectId: String?
        get() = app.coordinator.runningProjectId()

    fun setSrcLang(src: String) {
        _state.update { it.copy(srcLang = src) }
    }

    fun setAllowText(text: String) {
        _state.update { it.copy(allowText = text) }
    }

    fun clearNotices() {
        _state.update { it.copy(message = null, error = null) }
    }

    fun refresh() {
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val list = app.engine.listProjects()
                val curId = app.engine.currentProjectId() ?: list.firstOrNull()?.id
                val detail = curId?.let { runCatching { app.engine.getProject(it) }.getOrNull() }
                if (curId != null) {
                    app.activeProjectIdFlow.value = curId
                }
                list to detail
            }.onSuccess { (list, detail) ->
                _state.update { it.copy(projects = list, activeDetail = detail) }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun selectProject(id: String) {
        val activeRun = app.coordinator.runningProjectId()
        if (activeRun != null && activeRun != id) {
            _state.update { it.copy(error = "Jeda terjemahan proyek aktif dulu sebelum berpindah.") }
            return
        }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.setCurrentProject(id)
                val detail = app.engine.getProject(id)
                app.activeProjectIdFlow.value = id
                detail
            }.onSuccess { detail ->
                _state.update { it.copy(activeDetail = detail, error = null, message = "Proyek ${detail.id} dipilih") }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun deleteProject(id: String) {
        if (app.coordinator.isRunning(id)) {
            _state.update { it.copy(error = "Jeda terjemahan dulu sebelum menghapus proyek.") }
            return
        }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.deleteProject(id)
                app.prefsStore.clearProjectKeys(id)
                val list = app.engine.listProjects()
                val nextId = list.firstOrNull()?.id
                if (nextId != null) app.engine.setCurrentProject(nextId)
                app.activeProjectIdFlow.value = nextId
                val detail = nextId?.let { app.engine.getProject(it) }
                list to detail
            }.onSuccess { (list, detail) ->
                _state.update { it.copy(projects = list, activeDetail = detail, message = "Proyek dihapus", error = null) }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    private fun importListener(): ImportProgressListener = object : ImportProgressListener {
        private var lastEmitMs = 0L

        override fun onStep(message: String, current: UInt, total: UInt) {
            val now = System.currentTimeMillis()
            val curInt = current.toInt()
            val totalInt = total.toInt()
            if (curInt <= 1 || curInt >= totalInt || (now - lastEmitMs) >= 100L) {
                lastEmitMs = now
                _state.update {
                    it.copy(
                        progressMsg = message,
                        progressCur = curInt,
                        progressTotal = totalInt,
                    )
                }
            }
        }
    }

    fun importFolder(treeUri: Uri) {
        val src = _state.value.srcLang
        val allow = _state.value.allowText
        _state.update { it.copy(busy = true, progressMsg = "Memindai folder...", progressCur = 0, progressTotal = 1, error = null, message = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val sess = app.engine.beginImport(src, allow)
                app.safHelper.importFolderToSession(treeUri, sess) { msg, cur, total ->
                    _state.update { it.copy(progressMsg = msg, progressCur = cur, progressTotal = total) }
                }
                val detail = sess.finish(importListener())
                app.activeProjectIdFlow.value = detail.id
                detail
            }.onSuccess { detail ->
                val list = app.engine.listProjects()
                _state.update {
                    it.copy(
                        busy = false,
                        projects = list,
                        activeDetail = detail,
                        message = "Berhasil impor ${detail.engine}: ${detail.total} teks",
                    )
                }
            }.onFailure { t ->
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun importZip(uri: Uri) = importArchive(uri, isRgss3a = false)
    fun importRgss3a(uri: Uri) = importArchive(uri, isRgss3a = true)

    private fun importArchive(uri: Uri, isRgss3a: Boolean) {
        val src = _state.value.srcLang
        val allow = _state.value.allowText
        val label = if (isRgss3a) "Membaca Game.rgss3a..." else "Membaca arsip ZIP..."
        _state.update { it.copy(busy = true, progressMsg = label, progressCur = 0, progressTotal = 1, error = null, message = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val listener = importListener()
                val detail = app.safHelper.openSeekableOrStage(uri).use { staged ->
                    when (staged) {
                        is StagedInput.Fd -> {
                            staged.markTransferred()
                            if (isRgss3a) {
                                app.engine.importRgss3aFd(staged.fd, src, allow, listener)
                            } else {
                                app.engine.importZipFd(staged.fd, src, allow, listener)
                            }
                        }
                        is StagedInput.TempFile -> {
                            if (isRgss3a) {
                                app.engine.importRgss3aPath(staged.file.absolutePath, src, allow, listener)
                            } else {
                                app.engine.importZipPath(staged.file.absolutePath, src, allow, listener)
                            }
                        }
                    }
                }
                app.activeProjectIdFlow.value = detail.id
                detail
            }.onSuccess { detail ->
                val list = app.engine.listProjects()
                _state.update {
                    it.copy(
                        busy = false,
                        projects = list,
                        activeDetail = detail,
                        message = "Berhasil impor ${detail.engine}: ${detail.total} teks",
                    )
                }
            }.onFailure { t ->
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun importLangFiles(uris: List<Uri>) {
        if (uris.isEmpty()) return
        val src = _state.value.srcLang
        _state.update {
            it.copy(
                busy = true,
                progressMsg = "Membaca file bahasa...",
                progressCur = 0,
                progressTotal = uris.size,
                error = null,
                message = null,
            )
        }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val sess = app.engine.beginImportLang(src)
                val total = uris.size.coerceAtLeast(1)
                var lastEmitMs = 0L
                uris.forEachIndexed { idx, uri ->
                    val name = app.safHelper.queryFileName(uri)
                    val now = System.currentTimeMillis()
                    if (idx == 0 || idx == uris.lastIndex || (now - lastEmitMs) >= 100L) {
                        lastEmitMs = now
                        _state.update {
                            it.copy(
                                progressMsg = "Membaca $name (${idx + 1}/$total)",
                                progressCur = idx + 1,
                                progressTotal = total,
                            )
                        }
                    }
                    app.safHelper.openSeekableOrStage(uri).use { staged ->
                        when (staged) {
                            is StagedInput.Fd -> {
                                staged.markTransferred()
                                sess.addFileFd(name, staged.fd)
                            }
                            is StagedInput.TempFile -> {
                                app.safHelper.addTempFileToSession(sess, name, staged.file)
                            }
                        }
                    }
                }
                val detail = sess.finish(importListener())
                app.activeProjectIdFlow.value = detail.id
                detail
            }.onSuccess { detail ->
                val list = app.engine.listProjects()
                _state.update {
                    it.copy(
                        busy = false,
                        projects = list,
                        activeDetail = detail,
                        message = "Berhasil impor File bahasa: ${detail.total} teks (${detail.files} file)",
                    )
                }
            }.onFailure { t ->
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun exportBackup(dstUri: Uri) {
        val detail = _state.value.activeDetail ?: return
        _state.update { it.copy(busy = true, progressMsg = "Membuat cadangan...", error = null, message = null) }
        viewModelScope.launch(Dispatchers.IO) {
            val tmp = app.safHelper.createExportTempFile("backup-${detail.id}.zip")
            runCatching {
                app.engine.buildBackup(detail.id, tmp.absolutePath)
                app.safHelper.copyTempFileToUri(tmp, dstUri)
                val doneCount = _state.value.projects.find { it.id == detail.id }?.done?.toInt() ?: 0
                app.prefsStore.recordBackup(detail.id, doneCount)
            }.onSuccess {
                _state.update { it.copy(busy = false, message = "Cadangan berhasil disimpan.") }
            }.onFailure { t ->
                runCatching { if (tmp.exists()) tmp.delete() }
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun stageBackupForRestore(uri: Uri) {
        _state.update { it.copy(busy = true, progressMsg = "Memeriksa cadangan...", error = null, message = null) }
        viewModelScope.launch(Dispatchers.IO) {
            val tmp = app.safHelper.createRestoreTempFile()
            runCatching {
                app.safHelper.copyUriToTempFile(uri, tmp)
                val preview = app.engine.previewRestore(tmp.absolutePath)
                if (app.coordinator.isRunning(preview.projectId)) {
                    runCatching { tmp.delete() }
                    throw IllegalStateException("Jeda terjemahan proyek ${preview.projectId} dulu sebelum memulihkan cadangan.")
                }
                if (!preview.alreadyExists) {
                    val res = app.engine.restoreBackup(tmp.absolutePath, overwrite = false)
                    runCatching { tmp.delete() }
                    app.activeProjectIdFlow.value = res.projectId
                    val list = app.engine.listProjects()
                    Triple(null, null, list to res.detail)
                } else {
                    Triple(preview, tmp, null)
                }
            }.onSuccess { (preview, file, restoredPair) ->
                if (preview != null && file != null) {
                    _state.update { it.copy(busy = false, restorePreview = preview, pendingRestoreFile = file) }
                } else if (restoredPair != null) {
                    _state.update {
                        it.copy(
                            busy = false,
                            projects = restoredPair.first,
                            activeDetail = restoredPair.second,
                            message = "Cadangan proyek ${restoredPair.second.id} dipulihkan.",
                        )
                    }
                }
            }.onFailure { t ->
                runCatching { if (tmp.exists()) tmp.delete() }
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun confirmOverwriteRestore() {
        val file = _state.value.pendingRestoreFile ?: return
        val previewId = _state.value.restorePreview?.projectId
        if (previewId != null && app.coordinator.isRunning(previewId)) {
            _state.update { it.copy(error = "Jeda terjemahan proyek $previewId dulu sebelum menimpa.") }
            return
        }
        _state.update { it.copy(busy = true, restorePreview = null, pendingRestoreFile = null, progressMsg = "Memulihkan cadangan...") }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val res = app.engine.restoreBackup(file.absolutePath, overwrite = true)
                app.activeProjectIdFlow.value = res.projectId
                val list = app.engine.listProjects()
                list to res.detail
            }.onSuccess { (list, detail) ->
                _state.update {
                    it.copy(
                        busy = false,
                        projects = list,
                        activeDetail = detail,
                        message = "Cadangan ${detail.id} menimpa proyek lama.",
                    )
                }
            }.onFailure { t ->
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }.also {
                runCatching { if (file.exists()) file.delete() }
            }
        }
    }

    fun cancelRestorePreview() {
        val file = _state.value.pendingRestoreFile
        runCatching { file?.delete() }
        _state.update { it.copy(restorePreview = null, pendingRestoreFile = null) }
    }

    override fun onCleared() {
        _state.value.pendingRestoreFile?.let { runCatching { it.delete() } }
        super.onCleared()
    }
}
