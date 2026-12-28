package id.rpgtl.app.ui.translate

import android.app.Application
import android.content.Context
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.service.TranslationRequest
import id.rpgtl.app.service.TranslationService
import id.rpgtl.app.userMessage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.rpgtl_core.FfiCategoryStat
import uniffi.rpgtl_core.FfiCostEstimate
import uniffi.rpgtl_core.FfiProjectDetail

data class TranslateUiState(
    val project: FfiProjectDetail? = null,
    val categories: List<FfiCategoryStat> = emptyList(),
    val selectedCats: Set<String> = emptySet(),
    val estimate: FfiCostEstimate? = null,
    val remindBackup: Boolean = false,
    val doneCount: Int = 0,
    val busy: Boolean = false,
    val message: String? = null,
    val error: String? = null,
)

class TranslateViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as RpgtlApp
    private val _state = MutableStateFlow(TranslateUiState())
    val state: StateFlow<TranslateUiState> = _state.asStateFlow()
    private var estimateJob: Job? = null

    init {
        refresh()
    }

    fun refresh() {
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val pid = app.activeProjectIdFlow.value ?: app.engine.currentProjectId()
                    ?: return@runCatching null
                val detail = app.engine.getProject(pid)
                val cats = app.engine.categoryStats(pid)
                val doneTotal = cats.sumOf { it.done.toInt() }
                val remind = app.prefsStore.shouldRemindBackup(pid, doneTotal)
                Triple(detail, cats, remind to doneTotal)
            }.onSuccess { res ->
                if (res == null) {
                    _state.value = TranslateUiState()
                    return@onSuccess
                }
                val (detail, cats, remindPair) = res
                val nextSelected = if (_state.value.project?.id != detail.id || _state.value.selectedCats.isEmpty()) {
                    cats.map { it.category }.toSet()
                } else {
                    _state.value.selectedCats.intersect(cats.map { it.category }.toSet())
                }
                _state.update {
                    it.copy(
                        project = detail,
                        categories = cats,
                        selectedCats = nextSelected,
                        remindBackup = remindPair.first,
                        doneCount = remindPair.second,
                    )
                }
                recomputeEstimate(detail.id, nextSelected, cats.size)
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun setTarget(tgt: String) {
        val pid = _state.value.project?.id ?: return
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.setProjectTarget(pid, tgt)
                app.engine.getProject(pid)
            }.onSuccess { detail ->
                _state.update { it.copy(project = detail, message = "Bahasa target: $tgt", error = null) }
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun toggleCategory(cat: String) {
        val pid = _state.value.project?.id ?: return
        val next = _state.value.selectedCats.toMutableSet().apply {
            if (!add(cat)) remove(cat)
        }
        _state.update { it.copy(selectedCats = next) }
        recomputeEstimate(pid, next, _state.value.categories.size)
    }

    fun selectAllCategories() {
        val pid = _state.value.project?.id ?: return
        val all = _state.value.categories.map { it.category }.toSet()
        _state.update { it.copy(selectedCats = all) }
        recomputeEstimate(pid, all, all.size)
    }

    fun clearCategories() {
        val pid = _state.value.project?.id ?: return
        _state.update { it.copy(selectedCats = emptySet()) }
        recomputeEstimate(pid, emptySet(), _state.value.categories.size)
    }

    private fun recomputeEstimate(pid: String, selected: Set<String>, totalCats: Int) {
        estimateJob?.cancel()
        estimateJob = viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val catsArg = when {
                    selected.isEmpty() -> emptyList()
                    selected.size >= totalCats -> null
                    else -> selected.toList()
                }
                app.engine.estimateCost(pid, catsArg)
            }.onSuccess { est ->
                _state.update { it.copy(estimate = est) }
            }
        }
    }

    fun snoozeBackupReminder() {
        val pid = _state.value.project?.id ?: return
        app.prefsStore.snoozeBackupReminder(pid)
        _state.update { it.copy(remindBackup = false) }
    }

    fun startTranslation(context: Context) {
        val proj = _state.value.project ?: return
        val key = app.apiKeyFlow.value.trim()
        if (key.isEmpty()) {
            _state.update { it.copy(error = "API key belum diisi di tab Pengaturan.") }
            return
        }
        val selected = _state.value.selectedCats
        if (selected.isEmpty() && _state.value.categories.isNotEmpty()) {
            _state.update { it.copy(error = "Pilih minimal satu kategori.") }
            return
        }
        val catsArg = if (selected.size >= _state.value.categories.size) null else selected.toList()
        _state.update { it.copy(error = null, message = null) }
        TranslationService.startJob(
            context,
            TranslationRequest(
                projectId = proj.id,
                apiKey = key,
                cats = catsArg,
            ),
        )
    }

    fun pauseTranslation(context: Context) {
        TranslationService.pauseJob(context)
    }

    fun scanDoneEntries() {
        val pid = _state.value.project?.id ?: return
        _state.update { it.copy(busy = true, error = null, message = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.scanDoneEntries(pid)
            }.onSuccess { flagged ->
                _state.update {
                    it.copy(
                        busy = false,
                        message = if (flagged > 0uL) {
                            "$flagged entri 'done' ditandai error untuk diperiksa ulang."
                        } else {
                            "Tidak ditemukan masalah baru pada entri 'done'."
                        },
                    )
                }
                refresh()
            }.onFailure { t ->
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun resetSelectedCategories() {
        val pid = _state.value.project?.id ?: return
        val cats = _state.value.selectedCats.toList()
        if (cats.isEmpty()) return
        _state.update { it.copy(busy = true, error = null, message = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.resetCategories(pid, cats)
            }.onSuccess { count ->
                _state.update { it.copy(busy = false, message = "$count entri dikembalikan ke teks asli (pending).") }
                refresh()
            }.onFailure { t ->
                _state.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }
}
