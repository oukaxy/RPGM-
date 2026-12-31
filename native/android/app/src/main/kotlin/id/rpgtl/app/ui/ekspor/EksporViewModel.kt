package id.rpgtl.app.ui.ekspor

import android.app.Application
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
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
import uniffi.rpgtl_core.FfiExportResult
import uniffi.rpgtl_core.FfiProjectDetail
import uniffi.rpgtl_core.FfiRgssExportResult
import java.io.File

data class EksporUiState(
    val project: FfiProjectDetail? = null,
    val busy: Boolean = false,
    val patchResult: FfiExportResult? = null,
    val patchFile: File? = null,
    val rgssResult: FfiRgssExportResult? = null,
    val rgssFile: File? = null,
    val message: String? = null,
    val error: String? = null,
)

class EksporViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as RpgtlApp
    private val _state = MutableStateFlow(EksporUiState())
    val state: StateFlow<EksporUiState> = _state.asStateFlow()

    fun refresh() {
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val pid = app.activeProjectIdFlow.value ?: app.engine.currentProjectId() ?: return@runCatching null
                app.engine.getProject(pid)
            }.onSuccess { detail ->
                val prev = _state.value
                if (prev.project?.id != null && prev.project.id != detail?.id) {
                    deleteQuietly(prev.patchFile)
                    deleteQuietly(prev.rgssFile)
                    _state.update { it.copy(project = detail, patchFile = null, patchResult = null, rgssFile = null, rgssResult = null) }
                } else {
                    _state.update { it.copy(project = detail) }
                }
            }
        }
    }

    fun buildPatchZip() {
        val proj = _state.value.project ?: return
        val prevFile = _state.value.patchFile
        _state.update { it.copy(busy = true, error = null, message = null, patchResult = null, patchFile = null) }
        viewModelScope.launch(Dispatchers.IO) {
            deleteQuietly(prevFile)
            val outFile = app.safHelper.createExportTempFile("patch-${proj.id}.zip")
            runCatching {
                val model = app.engine.loadGlobalConfig().model
                val res = app.engine.exportPatchZip(proj.id, model, outFile.absolutePath, app.textMeasurer)
                res to if (res.ok && outFile.exists()) outFile else null
            }.onSuccess { (res, file) ->
                if (file == null) deleteQuietly(outFile)
                _state.update {
                    it.copy(
                        busy = false,
                        patchResult = res,
                        patchFile = file,
                        message = if (res.ok) "Patch ZIP siap disimpan atau dibagikan." else null,
                        error = if (!res.ok && res.problems.isNotEmpty()) "Verifikasi diff guard gagal. Patch tidak dibuat." else null,
                    )
                }
            }.onFailure { t ->
                deleteQuietly(outFile)
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun rebuildRgss3a(origUri: Uri) {
        val proj = _state.value.project ?: return
        val prevFile = _state.value.rgssFile
        _state.update { it.copy(busy = true, error = null, message = null, rgssResult = null, rgssFile = null) }
        viewModelScope.launch(Dispatchers.IO) {
            deleteQuietly(prevFile)
            val outFile = app.safHelper.createExportTempFile("Game-id-${proj.id}.rgss3a")
            runCatching {
                val model = app.engine.loadGlobalConfig().model
                val res = app.safHelper.openSeekableOrStage(origUri).use { staged ->
                    when (staged) {
                        is StagedInput.Fd -> {
                            staged.markTransferred()
                            app.engine.exportRgss3aRebuildFd(proj.id, model, staged.fd, outFile.absolutePath, app.textMeasurer)
                        }
                        is StagedInput.TempFile -> {
                            app.engine.exportRgss3aRebuildPath(proj.id, model, staged.file.absolutePath, outFile.absolutePath, app.textMeasurer)
                        }
                    }
                }
                res to if (res.ok && outFile.exists()) outFile else null
            }.onSuccess { (res, file) ->
                if (file == null) deleteQuietly(outFile)
                _state.update {
                    it.copy(
                        busy = false,
                        rgssResult = res,
                        rgssFile = file,
                        message = if (res.ok) "Arsip Game.rgss3a baru siap disimpan (${res.replaced} file diganti)." else null,
                        error = if (!res.ok && res.problems.isNotEmpty()) "Rebuild Game.rgss3a gagal verifikasi." else null,
                    )
                }
            }.onFailure { t ->
                deleteQuietly(outFile)
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun savePatchToUri(dstUri: Uri) {
        val file = _state.value.patchFile ?: return
        _state.update { it.copy(busy = true, error = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.safHelper.copyTempFileToUri(file, dstUri)
            }.onSuccess {
                _state.update { it.copy(busy = false, patchFile = null, message = "Patch ZIP tersimpan ke perangkat.") }
            }.onFailure { t ->
                _state.update { it.copy(busy = false, patchFile = null, error = t.userMessage()) }
            }
        }
    }

    fun saveRgssToUri(dstUri: Uri) {
        val file = _state.value.rgssFile ?: return
        _state.update { it.copy(busy = true, error = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.safHelper.copyTempFileToUri(file, dstUri)
            }.onSuccess {
                _state.update { it.copy(busy = false, rgssFile = null, message = "Game.rgss3a tersimpan ke perangkat.") }
            }.onFailure { t ->
                _state.update { it.copy(busy = false, rgssFile = null, error = t.userMessage()) }
            }
        }
    }

    fun createShareIntent(file: File, mime: String): Intent {
        val uri = FileProvider.getUriForFile(app, "${app.packageName}.fileprovider", file)
        return Intent(Intent.ACTION_SEND).apply {
            type = mime
            putExtra(Intent.EXTRA_STREAM, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
    }

    override fun onCleared() {
        deleteQuietly(_state.value.patchFile)
        deleteQuietly(_state.value.rgssFile)
        super.onCleared()
    }

    private fun deleteQuietly(file: File?) {
        if (file != null) {
            runCatching { if (file.exists()) file.delete() }
        }
    }
}
