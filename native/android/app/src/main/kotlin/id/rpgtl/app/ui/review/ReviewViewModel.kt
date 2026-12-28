package id.rpgtl.app.ui.review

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
import kotlinx.coroutines.withContext
import uniffi.rpgtl_core.FfiCategoryStat
import uniffi.rpgtl_core.FfiEntryDetail
import uniffi.rpgtl_core.FfiEntryFilter
import uniffi.rpgtl_core.FfiEntrySummary
import uniffi.rpgtl_core.FfiFilterActionPreview
import uniffi.rpgtl_core.FfiNeighborDirection
import uniffi.rpgtl_core.FfiReviewIssueFilter
import uniffi.rpgtl_core.FfiSameOriginalCount
import uniffi.rpgtl_core.FfiSearchMode
import uniffi.rpgtl_core.RpgtlException

data class ReviewUiState(
    val projectId: String? = null,
    val categories: List<FfiCategoryStat> = emptyList(),
    val filter: FfiEntryFilter = FfiEntryFilter(
        status = null,
        category = null,
        search = "",
        searchMode = FfiSearchMode.LOOSE,
        issue = FfiReviewIssueFilter.ALL,
    ),
    val page: Int = 0,
    val pageSize: Int = 50,
    val total: Long = 0,
    val items: List<FfiEntrySummary> = emptyList(),
    val filteredPreview: FfiFilterActionPreview? = null,
    val regexError: String? = null,
    val loading: Boolean = false,
    val message: String? = null,
    val error: String? = null,
    // Focus editor state
    val focusDetail: FfiEntryDetail? = null,
    val focusDraft: String = "",
    val focusReviewed: Boolean = false,
    val focusCheckLater: Boolean = false,
    val focusSkipped: Boolean = false,
    val focusDirty: Boolean = false,
    val focusSameCount: FfiSameOriginalCount? = null,
    val focusBusy: Boolean = false,
    val focusError: String? = null,
    val focusMessage: String? = null,
) {
    val hasActiveFilter: Boolean
        get() = !filter.status.isNullOrBlank() ||
            !filter.category.isNullOrBlank() ||
            filter.search.isNotBlank() ||
            filter.issue != FfiReviewIssueFilter.ALL
}

class ReviewViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as RpgtlApp
    private val _state = MutableStateFlow(ReviewUiState())
    val state: StateFlow<ReviewUiState> = _state.asStateFlow()
    private var loadJob: Job? = null

    init {
        refreshProjectAndQuery(resetPage = true)
    }

    fun refreshProjectAndQuery(resetPage: Boolean = false) {
        viewModelScope.launch(Dispatchers.IO) {
            val pid = app.activeProjectIdFlow.value ?: runCatching { app.engine.currentProjectId() }.getOrNull()
            if (pid == null) {
                _state.value = ReviewUiState()
                return@launch
            }
            val cats = runCatching { app.engine.categoryStats(pid) }.getOrDefault(emptyList())
            val changed = _state.value.projectId != pid
            val nextPage = if (resetPage || changed) 0 else _state.value.page
            _state.update {
                it.copy(
                    projectId = pid,
                    categories = cats,
                    page = nextPage,
                )
            }
            loadPage(pid, _state.value.filter, nextPage, includePreview = true)
        }
    }

    fun updateSearchText(query: String) {
        val next = _state.value.filter.copy(search = query)
        _state.update { it.copy(filter = next, regexError = null) }
    }

    fun updateFilter(transform: (FfiEntryFilter) -> FfiEntryFilter) {
        val next = transform(_state.value.filter)
        _state.update { it.copy(filter = next, page = 0, regexError = null, message = null, error = null) }
        val pid = _state.value.projectId ?: return
        loadPage(pid, next, 0, includePreview = true)
    }

    fun applySearch() {
        val pid = _state.value.projectId ?: return
        _state.update { it.copy(page = 0, regexError = null) }
        loadPage(pid, _state.value.filter, 0, includePreview = true)
    }

    fun goToPage(nextPage: Int) {
        val pid = _state.value.projectId ?: return
        val maxPage = ((_state.value.total - 1L).coerceAtLeast(0L) / _state.value.pageSize.toLong()).toInt()
        val clamped = nextPage.coerceIn(0, maxPage)
        _state.update { it.copy(page = clamped) }
        loadPage(pid, _state.value.filter, clamped, includePreview = false)
    }

    private fun loadPage(
        pid: String,
        filter: FfiEntryFilter,
        page: Int,
        includePreview: Boolean,
    ) {
        loadJob?.cancel()
        _state.update { it.copy(loading = true) }
        loadJob = viewModelScope.launch(Dispatchers.IO) {
            try {
                val res = app.engine.queryEntries(pid, filter, page.toUInt(), app.textMeasurer)
                val filterActive = !filter.status.isNullOrBlank() ||
                    !filter.category.isNullOrBlank() ||
                    filter.search.isNotBlank() ||
                    filter.issue != FfiReviewIssueFilter.ALL
                val preview = when {
                    !filterActive -> null
                    includePreview || _state.value.filteredPreview == null ->
                        app.engine.previewFilteredAction(pid, filter, app.textMeasurer)
                    else -> _state.value.filteredPreview
                }
                _state.update {
                    it.copy(
                        loading = false,
                        items = res.items,
                        total = res.total.toLong(),
                        page = res.page.toInt(),
                        pageSize = res.pageSize.toInt().coerceAtLeast(1),
                        filteredPreview = preview,
                        regexError = null,
                        error = null,
                    )
                }
            } catch (e: RpgtlException.InvalidRegex) {
                // Keep previous filter state intact and surface inline regex error.
                _state.update { it.copy(loading = false, regexError = "Regex tidak valid: ${e.v1}") }
            } catch (t: Throwable) {
                _state.update { it.copy(loading = false, error = t.userMessage()) }
            }
        }
    }

    fun bulkReplace(find: String, replace: String, caseSensitive: Boolean) {
        val pid = _state.value.projectId ?: return
        val filter = _state.value.filter
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.bulkReplace(pid, filter, find, replace, caseSensitive, app.textMeasurer)
            }.onSuccess { r ->
                _state.update {
                    it.copy(
                        message = "Diganti pada ${r.updated} entri (${r.skippedEscapes} kode escape dilewati aman).",
                        error = null,
                    )
                }
                loadPage(pid, filter, _state.value.page, includePreview = true)
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun markRetranslateFiltered() {
        val pid = _state.value.projectId ?: return
        val filter = _state.value.filter
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.markRetranslateFiltered(pid, filter, app.textMeasurer)
            }.onSuccess { m ->
                _state.update {
                    it.copy(
                        message = "${m.entries} entri ditandai untuk diterjemah ulang (${m.cacheCleared} cache dihapus).",
                        error = null,
                    )
                }
                loadPage(pid, filter, _state.value.page, includePreview = true)
            }.onFailure { t ->
                _state.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun startRetranslateFiltered(context: Context) {
        if (app.coordinator.isRunning()) {
            _state.update { it.copy(error = "Jeda terjemahan yang sedang berjalan terlebih dahulu.") }
            return
        }
        val pid = _state.value.projectId ?: return
        val key = app.apiKeyFlow.value.trim()
        if (key.isEmpty()) {
            _state.update { it.copy(error = "API key belum diisi di tab Pengaturan.") }
            return
        }
        TranslationService.startJob(
            context,
            TranslationRequest(
                projectId = pid,
                apiKey = key,
                filter = _state.value.filter,
            ),
        )
        _state.update { it.copy(message = "Pekerjaan terjemah ulang hasil filter dimulai di latar belakang.", error = null) }
    }

    // ===== Focus Review Editor =====

    fun loadFocusEntry(entryId: Long) {
        val pid = _state.value.projectId ?: app.activeProjectIdFlow.value ?: return
        _state.update {
            it.copy(
                focusBusy = true,
                focusDetail = if (it.focusDetail?.id == entryId) it.focusDetail else null,
                focusError = null,
                focusMessage = null,
            )
        }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                val detail = app.engine.getEntryDetail(pid, entryId)
                val same = app.engine.countSameOriginal(pid, entryId, detail.translation)
                detail to same
            }.onSuccess { (detail, same) ->
                _state.update {
                    it.copy(
                        focusBusy = false,
                        focusDetail = detail,
                        focusDraft = detail.translation,
                        focusReviewed = detail.reviewed,
                        focusCheckLater = detail.checkLater,
                        focusSkipped = detail.status == "skipped",
                        focusDirty = false,
                        focusSameCount = same,
                    )
                }
            }.onFailure { t ->
                _state.update { it.copy(focusBusy = false, focusError = t.userMessage()) }
            }
        }
    }

    fun updateFocusDraft(text: String) {
        val pid = _state.value.projectId ?: return
        val id = _state.value.focusDetail?.id ?: return
        _state.update { it.copy(focusDraft = text, focusDirty = true) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.countSameOriginal(pid, id, text)
            }.onSuccess { same ->
                _state.update { st ->
                    if (st.focusDetail?.id == id) st.copy(focusSameCount = same) else st
                }
            }
        }
    }

    fun setFocusReviewed(value: Boolean) {
        _state.update { it.copy(focusReviewed = value) }
        persistFlagsOnly(reviewed = value, checkLater = null, skipped = null)
    }

    fun setFocusCheckLater(value: Boolean) {
        _state.update { it.copy(focusCheckLater = value) }
        persistFlagsOnly(reviewed = null, checkLater = value, skipped = null)
    }

    fun setFocusSkipped(value: Boolean) {
        _state.update { it.copy(focusSkipped = value) }
        persistFlagsOnly(reviewed = null, checkLater = null, skipped = value)
    }

    private fun persistFlagsOnly(reviewed: Boolean?, checkLater: Boolean?, skipped: Boolean?) {
        val pid = _state.value.projectId ?: return
        val id = _state.value.focusDetail?.id ?: return
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.setEntryFlags(pid, id, reviewed, checkLater, skipped)
            }.onFailure { t ->
                _state.update { it.copy(focusError = t.userMessage()) }
            }
        }
    }

    fun saveFocusEdit(onDone: (() -> Unit)? = null) {
        val pid = _state.value.projectId ?: return
        val detail = _state.value.focusDetail ?: run {
            onDone?.invoke()
            return
        }
        val draft = _state.value.focusDraft
        val reviewed = _state.value.focusReviewed
        _state.update { it.copy(focusBusy = true, focusError = null) }
        viewModelScope.launch {
            try {
                val updated = withContext(Dispatchers.IO) {
                    app.engine.saveEntryEdit(pid, detail.id, draft, reviewed)
                    app.engine.getEntryDetail(pid, detail.id)
                }
                _state.update {
                    it.copy(
                        focusBusy = false,
                        focusDetail = updated,
                        focusDirty = false,
                        focusMessage = "Tersimpan.",
                    )
                }
                loadPage(pid, _state.value.filter, _state.value.page, includePreview = false)
                onDone?.invoke()
            } catch (t: Throwable) {
                _state.update { it.copy(focusBusy = false, focusError = t.userMessage()) }
            }
        }
    }

    fun applyToSameOriginal() {
        val pid = _state.value.projectId ?: return
        val detail = _state.value.focusDetail ?: return
        val draft = _state.value.focusDraft
        val reviewed = _state.value.focusReviewed
        _state.update { it.copy(focusBusy = true, focusError = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.saveEntryEdit(pid, detail.id, draft, reviewed)
                val n = app.engine.applyToSameOriginal(pid, detail.id, draft, reviewed)
                val same = app.engine.countSameOriginal(pid, detail.id, draft)
                val updated = app.engine.getEntryDetail(pid, detail.id)
                Triple(n, same, updated)
            }.onSuccess { (n, same, updated) ->
                _state.update {
                    it.copy(
                        focusBusy = false,
                        focusDetail = updated,
                        focusReviewed = updated.reviewed,
                        focusCheckLater = updated.checkLater,
                        focusSkipped = updated.status == "skipped",
                        focusDirty = false,
                        focusSameCount = same,
                        focusMessage = "Diterapkan ke $n teks lain yang sama persis.",
                    )
                }
                loadPage(pid, _state.value.filter, _state.value.page, includePreview = true)
            }.onFailure { t ->
                _state.update { it.copy(focusBusy = false, focusError = t.userMessage()) }
            }
        }
    }

    fun retranslateFocusEntry() {
        val pid = _state.value.projectId ?: return
        val detail = _state.value.focusDetail ?: return
        val key = app.apiKeyFlow.value.trim()
        if (key.isEmpty()) {
            _state.update { it.copy(focusError = "API key belum diisi di Pengaturan.") }
            return
        }
        _state.update { it.copy(focusBusy = true, focusError = null, focusMessage = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.retranslateEntry(pid, detail.id, key, app.textMeasurer)
                app.engine.getEntryDetail(pid, detail.id)
            }.onSuccess { updated ->
                val same = app.engine.countSameOriginal(pid, updated.id, updated.translation)
                _state.update {
                    it.copy(
                        focusBusy = false,
                        focusDetail = updated,
                        focusDraft = updated.translation,
                        focusReviewed = updated.reviewed,
                        focusCheckLater = updated.checkLater,
                        focusSkipped = updated.status == "skipped",
                        focusDirty = false,
                        focusSameCount = same,
                        focusMessage = "Berhasil diterjemah ulang.",
                    )
                }
                loadPage(pid, _state.value.filter, _state.value.page, includePreview = false)
            }.onFailure { t ->
                _state.update { it.copy(focusBusy = false, focusError = t.userMessage()) }
            }
        }
    }

    fun navigateNeighbor(dir: FfiNeighborDirection, onNavigate: (Long) -> Unit) {
        val pid = _state.value.projectId ?: return
        val detail = _state.value.focusDetail ?: return
        val filter = _state.value.filter
        val draft = _state.value.focusDraft
        val reviewed = _state.value.focusReviewed
        val dirty = _state.value.focusDirty
        _state.update { it.copy(focusBusy = true, focusError = null) }
        viewModelScope.launch {
            try {
                // Find neighbor BEFORE saving dirty edit so status/issue filter still contains current entry.
                val nextId = withContext(Dispatchers.IO) {
                    val found = app.engine.getNeighborEntryId(pid, filter, detail.id, dir, app.textMeasurer)
                    if (dirty) {
                        app.engine.saveEntryEdit(pid, detail.id, draft, reviewed)
                    }
                    found
                }
                _state.update { it.copy(focusBusy = false, focusDirty = false) }
                if (nextId != null) {
                    onNavigate(nextId)
                } else {
                    _state.update { it.copy(focusMessage = "Tidak ada entri berikutnya untuk filter ini.") }
                }
                if (dirty) loadPage(pid, filter, _state.value.page, includePreview = false)
            } catch (t: Throwable) {
                _state.update { it.copy(focusBusy = false, focusError = t.userMessage()) }
            }
        }
    }

    fun flushDirtyAndBack(onBack: () -> Unit) {
        if (!_state.value.focusDirty) {
            onBack()
            return
        }
        saveFocusEdit(onDone = onBack)
    }
}
