package id.rpgtl.app.ui.pengaturan

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.userMessage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.rpgtl_core.FfiGlobalConfig
import uniffi.rpgtl_core.FfiProjectConfig
import uniffi.rpgtl_core.FfiProjectDetail
import uniffi.rpgtl_core.FfiStorageStats

data class PengaturanUiState(
    val globalCfg: FfiGlobalConfig? = null,
    val activeProject: FfiProjectDetail? = null,
    val projectCfg: FfiProjectConfig? = null,
    val apiKey: String = "",
    val rememberKey: Boolean = false,
    val storageStats: FfiStorageStats? = null,
    val testResult: String? = null,
    val testing: Boolean = false,
    val message: String? = null,
    val error: String? = null,
)

class PengaturanViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as RpgtlApp
    private val _state = MutableStateFlow(PengaturanUiState())
    val state: StateFlow<PengaturanUiState> = _state.asStateFlow()

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val g = app.engine.loadGlobalConfig()
                val pid = app.activeProjectIdFlow.value ?: app.engine.currentProjectId()
                val proj = pid?.let { runCatching { app.engine.getProject(it) }.getOrNull() }
                val pcfg = proj?.let { runCatching { app.engine.loadProjectConfig(it.id) }.getOrNull() }
                val stats = app.engine.storageStats()
                arrayOf(g, proj, pcfg, stats)
            }.onSuccess { arr ->
                _state.update {
                    it.copy(
                        globalCfg = arr[0] as FfiGlobalConfig,
                        activeProject = arr[1] as FfiProjectDetail?,
                        projectCfg = arr[2] as FfiProjectConfig?,
                        storageStats = arr[3] as FfiStorageStats,
                        apiKey = app.apiKeyFlow.value,
                        rememberKey = app.prefsStore.rememberKey,
                    )
                }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun updateGlobal(transform: (FfiGlobalConfig) -> FfiGlobalConfig) {
        _state.update { st ->
            st.globalCfg?.let { st.copy(globalCfg = transform(it)) } ?: st
        }
    }

    fun updateProjectCfg(transform: (FfiProjectConfig) -> FfiProjectConfig) {
        _state.update { st ->
            st.projectCfg?.let { st.copy(projectCfg = transform(it)) } ?: st
        }
    }

    fun setApiKey(key: String) {
        _state.update { it.copy(apiKey = key) }
        app.apiKeyFlow.value = key
        app.keyWarningFlow.value = null
        if (_state.value.rememberKey) {
            runCatching { app.keyVault.save(key) }
        }
    }

    fun setRememberKey(remember: Boolean) {
        _state.update { it.copy(rememberKey = remember) }
        app.prefsStore.rememberKey = remember
        runCatching {
            if (remember) {
                app.keyVault.save(_state.value.apiKey)
            } else {
                app.keyVault.clear()
            }
        }.onFailure { t ->
            _state.update { it.copy(error = t.userMessage()) }
        }
    }

    fun saveGlobal() {
        val g = _state.value.globalCfg ?: return
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.saveGlobalConfig(g)
            }.onSuccess {
                _state.update { it.copy(message = "Pengaturan global disimpan.", error = null) }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun saveProject() {
        val pid = _state.value.activeProject?.id ?: return
        val p = _state.value.projectCfg ?: return
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.saveProjectConfig(pid, p)
            }.onSuccess {
                _state.update { it.copy(message = "Pengaturan proyek $pid disimpan.", error = null) }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun testConnection() {
        val g = _state.value.globalCfg ?: return
        val key = _state.value.apiKey
        _state.update { it.copy(testing = true, testResult = null, error = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.testConnection(g, key)
            }.onSuccess { res ->
                _state.update {
                    it.copy(
                        testing = false,
                        testResult = "OK: \"${res.reply}\" (${res.tokensIn} in / ${res.tokensOut} out token)",
                    )
                }
            }.onFailure { t ->
                _state.update { it.copy(testing = false, testResult = "Gagal: ${t.userMessage()}") }
            }
        }
    }

    fun clearCache() {
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.clearCache()
                app.engine.storageStats()
            }.onSuccess { stats ->
                _state.update { it.copy(storageStats = stats, message = "Cache terjemahan dikosongkan.", error = null) }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun resetAllData() {
        if (app.coordinator.isRunning()) {
            _state.update { it.copy(error = "Jeda terjemahan dulu sebelum menghapus semua data.") }
            return
        }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.resetAll()
                app.keyVault.clear()
                app.prefsStore.clearAll()
                app.apiKeyFlow.value = ""
                app.activeProjectIdFlow.value = null
            }.onSuccess {
                _state.update { it.copy(message = "Semua data lokal telah dihapus.", error = null) }
                refresh()
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }
}
