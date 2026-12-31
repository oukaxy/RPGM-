package id.rpgtl.app.ui.review

import android.app.Application
import android.content.Context
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.service.TranslationRequest
import id.rpgtl.app.service.TranslationService
import id.rpgtl.app.userMessage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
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
) {
    val hasActiveFilter: Boolean
        get() = !filter.status.isNullOrBlank() ||
            !filter.category.isNullOrBlank() ||
            filter.search.isNotBlank() ||
            filter.issue != FfiReviewIssueFilter.ALL
}

data class FocusReviewUiState(
    val detail: FfiEntryDetail? = null,
    val draft: String = "",
    val reviewed: Boolean = false,
    val checkLater: Boolean = false,
    val skipped: Boolean = false,
    val dirty: Boolean = false,
    val sameCount: FfiSameOriginalCount? = null,
    val busy: Boolean = false,
    val error: String? = null,
    val message: String? = null,
)

class ReviewViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as RpgtlApp
    private val _state = MutableStateFlow(ReviewUiState())
    val state: StateFlow<ReviewUiState> = _state.asStateFlow()

    private val _focusState = MutableStateFlow(FocusReviewUiState())
    val focusState: StateFlow<FocusReviewUiState> = _focusState.asStateFlow()

    private var loadJob: Job? = null
    private var focusLoadJob: Job? = null
    private var sameCountJob: Job? = null

    fun refreshProjectAndQuery(resetPage: Boolean = false) {
        viewModelScope.launch(Dispatchers.IO) {
            val pid = app.activeProjectIdFlow.value ?: runCatching { app.engine.currentProjectId() }.getOrNull()
            if (pid == null) {
                _state.value = ReviewUiState()
                _focusState.value = FocusReviewUiState()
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
                val filterActive = !filter.status.isNullOrBlank() ||
                    !filter.category.isNullOrBlank() ||
                    filter.search.isNotBlank() ||
                    filter.issue != FfiReviewIssueFilter.ALL
                val (res, preview) = if (filterActive && (includePreview || _state.value.filteredPreview == null)) {
                    val combined = app.engine.queryEntriesWithPreview(pid, filter, page.toUInt(), app.textMeasurer)
                    combined.page to combined.preview
                } else {
                    val pageOnly = app.engine.queryEntries(pid, filter, page.toUInt(), app.textMeasurer)
                    pageOnly to if (filterActive) _state.value.filteredPreview else null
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
            } catch (e: CancellationException) {
                throw e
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
        focusLoadJob?.cancel()
        sameCountJob?.cancel()
        _focusState.update {
            it.copy(
                busy = true,
                detail = if (it.detail?.id == entryId) it.detail else null,
                error = null,
                message = null,
            )
        }
        focusLoadJob = viewModelScope.launch(Dispatchers.IO) {
            try {
                val detail = app.engine.getEntryDetail(pid, entryId)
                val same = app.engine.countSameOriginal(pid, entryId, detail.translation)
                _focusState.update {
                    it.copy(
                        busy = false,
                        detail = detail,
                        draft = detail.translation,
                        reviewed = detail.reviewed,
                        checkLater = detail.checkLater,
                        skipped = detail.status == "skipped",
                        dirty = false,
                        sameCount = same,
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                _focusState.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun updateFocusDraft(text: String) {
        val pid = _state.value.projectId ?: return
        val id = _focusState.value.detail?.id ?: return
        _focusState.update { it.copy(draft = text, dirty = true) }
        sameCountJob?.cancel()
        sameCountJob = viewModelScope.launch(Dispatchers.IO) {
            delay(200L)
            try {
                val same = app.engine.countSameOriginal(pid, id, text)
                _focusState.update { st ->
                    if (st.detail?.id == id) st.copy(sameCount = same) else st
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Throwable) {
                // Keep previous count if transient lookup fails while typing.
            }
        }
    }

    fun setFocusReviewed(value: Boolean) {
        _focusState.update { it.copy(reviewed = value) }
        persistFlagsOnly(reviewed = value, checkLater = null, skipped = null)
    }

    fun setFocusCheckLater(value: Boolean) {
        _focusState.update { it.copy(checkLater = value) }
        persistFlagsOnly(reviewed = null, checkLater = value, skipped = null)
    }

    fun setFocusSkipped(value: Boolean) {
        _focusState.update { it.copy(skipped = value) }
        persistFlagsOnly(reviewed = null, checkLater = null, skipped = value)
    }

    private fun persistFlagsOnly(reviewed: Boolean?, checkLater: Boolean?, skipped: Boolean?) {
        val pid = _state.value.projectId ?: return
        val id = _focusState.value.detail?.id ?: return
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.setEntryFlags(pid, id, reviewed, checkLater, skipped)
            }.onFailure { t ->
                _focusState.update { it.copy(error = t.userMessage()) }
            }
        }
    }

    fun saveFocusEdit(onDone: (() -> Unit)? = null) {
        val pid = _state.value.projectId ?: return
        val fs = _focusState.value
        val detail = fs.detail ?: run {
            onDone?.invoke()
            return
        }
        val draft = fs.draft
        val reviewed = fs.reviewed
        _focusState.update { it.copy(busy = true, error = null) }
        viewModelScope.launch {
            try {
                val updated = withContext(Dispatchers.IO) {
                    app.engine.saveEntryEdit(pid, detail.id, draft, reviewed)
                    app.engine.getEntryDetail(pid, detail.id)
                }
                _focusState.update {
                    it.copy(
                        busy = false,
                        detail = updated,
                        dirty = false,
                        message = "Tersimpan.",
                    )
                }
                loadPage(pid, _state.value.filter, _state.value.page, includePreview = false)
                onDone?.invoke()
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                _focusState.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun applyToSameOriginal() {
        val pid = _state.value.projectId ?: return
        val fs = _focusState.value
        val detail = fs.detail ?: return
        val draft = fs.draft
        val reviewed = fs.reviewed
        _focusState.update { it.copy(busy = true, error = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.saveEntryEdit(pid, detail.id, draft, reviewed)
                val n = app.engine.applyToSameOriginal(pid, detail.id, draft, reviewed)
                val same = app.engine.countSameOriginal(pid, detail.id, draft)
                val updated = app.engine.getEntryDetail(pid, detail.id)
                Triple(n, same, updated)
            }.onSuccess { (n, same, updated) ->
                _focusState.update {
                    it.copy(
                        busy = false,
                        detail = updated,
                        reviewed = updated.reviewed,
                        checkLater = updated.checkLater,
                        skipped = updated.status == "skipped",
                        dirty = false,
                        sameCount = same,
                        message = "Diterapkan ke $n teks lain yang sama persis.",
                    )
                }
                loadPage(pid, _state.value.filter, _state.value.page, includePreview = true)
            }.onFailure { t ->
                _focusState.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun retranslateFocusEntry() {
        val pid = _state.value.projectId ?: return
        val detail = _focusState.value.detail ?: return
        val key = app.apiKeyFlow.value.trim()
        if (key.isEmpty()) {
            _focusState.update { it.copy(error = "API key belum diisi di Pengaturan.") }
            return
        }
        _focusState.update { it.copy(busy = true, error = null, message = null) }
        viewModelScope.launch(Dispatchers.IO) {
            runCatching {
                app.engine.retranslateEntry(pid, detail.id, key, app.textMeasurer)
                app.engine.getEntryDetail(pid, detail.id)
            }.onSuccess { updated ->
                val same = app.engine.countSameOriginal(pid, updated.id, updated.translation)
                _focusState.update {
                    it.copy(
                        busy = false,
                        detail = updated,
                        draft = updated.translation,
                        reviewed = updated.reviewed,
                        checkLater = updated.checkLater,
                        skipped = updated.status == "skipped",
                        dirty = false,
                        sameCount = same,
                        message = "Berhasil diterjemah ulang.",
                    )
                }
                loadPage(pid, _state.value.filter, _state.value.page, includePreview = false)
            }.onFailure { t ->
                _focusState.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun navigateNeighbor(dir: FfiNeighborDirection, onNavigate: (Long) -> Unit) {
        val pid = _state.value.projectId ?: return
        val fs = _focusState.value
        val detail = fs.detail ?: return
        val filter = _state.value.filter
        val draft = fs.draft
        val reviewed = fs.reviewed
        val dirty = fs.dirty
        _focusState.update { it.copy(busy = true, error = null) }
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
                _focusState.update { it.copy(busy = false, dirty = false) }
                if (nextId != null) {
                    onNavigate(nextId)
                } else {
                    _focusState.update { it.copy(message = "Tidak ada entri berikutnya untuk filter ini.") }
                }
                if (dirty) loadPage(pid, filter, _state.value.page, includePreview = false)
            } catch (e: CancellationException) {
                throw e
            } catch (t: Throwable) {
                _focusState.update { it.copy(busy = false, error = t.userMessage()) }
            }
        }
    }

    fun flushDirtyAndBack(onBack: () -> Unit) {
        if (!_focusState.value.dirty) {
            onBack()
            return
        }
        saveFocusEdit(onDone = onBack)
    }
}
