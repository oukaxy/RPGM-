package id.rpgtl.app.ui.review

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.service.JobUiState
import id.rpgtl.app.ui.common.CompactButtonPadding
import id.rpgtl.app.ui.common.NoticeBanner
import id.rpgtl.app.ui.common.SectionCard
import id.rpgtl.app.ui.common.StatusBadge
import id.rpgtl.app.ui.common.TwoTapConfirmButton
import id.rpgtl.app.ui.common.formatCount
import id.rpgtl.app.ui.theme.BadgeShape
import id.rpgtl.app.ui.theme.CardShape
import id.rpgtl.app.ui.theme.ControlShape
import id.rpgtl.app.ui.theme.statusEdgeColor
import uniffi.rpgtl_core.FfiEntrySummary
import uniffi.rpgtl_core.FfiReviewIssueFilter
import uniffi.rpgtl_core.FfiSearchMode

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun ReviewScreen(
    vm: ReviewViewModel,
    onOpenFocus: (Long) -> Unit,
    onRequestNotifPermission: () -> Unit = {},
) {
    val state by vm.state.collectAsState()
    val context = LocalContext.current
    val app = context.applicationContext as RpgtlApp
    val activePid by app.activeProjectIdFlow.collectAsState()
    val jobState by app.coordinator.state.collectAsState()
    val isRunning = jobState is JobUiState.Running || jobState is JobUiState.Pausing
    val listState = rememberLazyListState()

    var showFilterSheet by remember { mutableStateOf(false) }
    var showBulkReplace by remember { mutableStateOf(false) }
    var cutRiskTooltip by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(activePid, jobState is JobUiState.Finished, jobState is JobUiState.QuotaPaused) {
        vm.refreshProjectAndQuery(resetPage = false)
    }

    cutRiskTooltip?.let { tip ->
        AlertDialog(
            onDismissRequest = { cutRiskTooltip = null },
            title = { Text("Mungkin terpotong") },
            text = { Text(tip) },
            confirmButton = {
                TextButton(onClick = { cutRiskTooltip = null }) { Text("Tutup") }
            },
        )
    }

    if (showBulkReplace) {
        var findTxt by remember { mutableStateOf("") }
        var replaceTxt by remember { mutableStateOf("") }
        var caseSensitive by remember { mutableStateOf(true) }
        AlertDialog(
            onDismissRequest = { showBulkReplace = false },
            title = { Text("Ganti kata massal") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "Berlaku untuk hasil filter aktif (${formatCount(state.total)} entri). Kode escape game tidak akan disentuh.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    OutlinedTextField(
                        value = findTxt,
                        onValueChange = { findTxt = it },
                        placeholder = { Text("Teks yang dicari") },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = replaceTxt,
                        onValueChange = { replaceTxt = it },
                        placeholder = { Text("Ganti menjadi") },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { caseSensitive = !caseSensitive },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(checked = caseSensitive, onCheckedChange = { caseSensitive = it })
                        Text("Peka huruf besar/kecil", style = MaterialTheme.typography.bodyMedium)
                    }
                }
            },
            confirmButton = {
                Button(
                    onClick = {
                        vm.bulkReplace(findTxt, replaceTxt, caseSensitive)
                        showBulkReplace = false
                    },
                    enabled = findTxt.isNotEmpty(),
                    shape = ControlShape,
                ) {
                    Text("Jalankan")
                }
            },
            dismissButton = {
                TextButton(onClick = { showBulkReplace = false }) { Text("Batal") }
            },
        )
    }

    if (showFilterSheet) {
        ModalBottomSheet(
            onDismissRequest = { showFilterSheet = false },
            containerColor = MaterialTheme.colorScheme.surface,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Filter Review", style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))

                Text("Status", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    val statuses = listOf(
                        null to "Semua",
                        "done" to "Selesai",
                        "edited" to "Diedit",
                        "error" to "Error",
                        "pending" to "Pending",
                        "skipped" to "Dilewati",
                        "unchecked" to "Belum dicek",
                        "check_later" to "Cek nanti",
                    )
                    statuses.forEach { (code, label) ->
                        FilterChip(
                            selected = state.filter.status == code,
                            onClick = { vm.updateFilter { it.copy(status = code) } },
                            shape = ControlShape,
                            label = { Text(label, maxLines = 1, softWrap = false) },
                        )
                    }
                }

                Text("Masalah / Pemeriksaan", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    val issues = listOf(
                        FfiReviewIssueFilter.ALL to "Semua",
                        FfiReviewIssueFilter.CODE_DIFF to "Kode berubah",
                        FfiReviewIssueFilter.CUT_RISK to "Mungkin terpotong",
                        FfiReviewIssueFilter.LONG_LINE to "Baris panjang",
                        FfiReviewIssueFilter.FOREIGN to "Kata asing PT/ES",
                        FfiReviewIssueFilter.STRAY to "Aksara asing/Jepang",
                        FfiReviewIssueFilter.ENGLISH_LEFT to "Ada kata Inggris",
                        FfiReviewIssueFilter.LEFT_UNTRANSLATED to "Belum diterjemahkan",
                    )
                    issues.forEach { (issue, label) ->
                        FilterChip(
                            selected = state.filter.issue == issue,
                            onClick = { vm.updateFilter { it.copy(issue = issue) } },
                            shape = ControlShape,
                            label = { Text(label, maxLines = 1, softWrap = false) },
                        )
                    }
                }

                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = {
                            vm.updateFilter {
                                it.copy(
                                    status = null,
                                    category = null,
                                    search = "",
                                    issue = FfiReviewIssueFilter.ALL,
                                )
                            }
                            showFilterSheet = false
                        },
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text("Reset", maxLines = 1, softWrap = false)
                    }
                    Button(
                        onClick = { showFilterSheet = false },
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text("Tutup", maxLines = 1, softWrap = false)
                    }
                }
                Spacer(modifier = Modifier.height(20.dp))
            }
        }
    }

    if (state.projectId == null) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Review", style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.SemiBold))
            SectionCard {
                Text(
                    "Pilih proyek terlebih dahulu di tab Proyek.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        return
    }

    val totalPages = ((state.total - 1L).coerceAtLeast(0L) / state.pageSize.toLong()).toInt() + 1

    Column(modifier = Modifier.fillMaxSize()) {
        // Header + category strip + search bar
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Review",
                        style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.SemiBold),
                        maxLines = 1,
                    )
                    Text(
                        text = "${formatCount(state.total)} entri",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { showBulkReplace = true },
                        shape = ControlShape,
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                        modifier = Modifier.heightIn(min = 42.dp),
                    ) {
                        Text("Ganti", maxLines = 1, softWrap = false)
                    }
                    Button(
                        onClick = { showFilterSheet = true },
                        shape = ControlShape,
                        contentPadding = PaddingValues(horizontal = 14.dp, vertical = 8.dp),
                        modifier = Modifier.heightIn(min = 42.dp),
                    ) {
                        Text("Filter", maxLines = 1, softWrap = false)
                    }
                }
            }

            if (state.categories.isNotEmpty()) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    FilterChip(
                        selected = state.filter.category == null,
                        onClick = { vm.updateFilter { it.copy(category = null) } },
                        shape = ControlShape,
                        label = { Text("Semua", maxLines = 1, softWrap = false) },
                    )
                    state.categories.forEach { c ->
                        val pct = if (c.active > 0uL) ((c.done * 100uL) / c.active).toInt() else 0
                        FilterChip(
                            selected = state.filter.category == c.category,
                            onClick = {
                                vm.updateFilter {
                                    it.copy(category = if (it.category == c.category) null else c.category)
                                }
                            },
                            shape = ControlShape,
                            label = { Text("${c.category} $pct%", maxLines = 1, softWrap = false) },
                        )
                    }
                }
            }

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedTextField(
                    value = state.filter.search,
                    onValueChange = vm::updateSearchText,
                    placeholder = { Text("Cari teks, pembicara, file", maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    shape = ControlShape,
                    singleLine = true,
                    isError = state.regexError != null,
                    modifier = Modifier.weight(1f),
                )
                Button(
                    onClick = vm::applySearch,
                    shape = ControlShape,
                    contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp),
                    modifier = Modifier.height(52.dp),
                ) {
                    Text("Cari", maxLines = 1, softWrap = false)
                }
            }

            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf(
                    FfiSearchMode.LOOSE to "Longgar",
                    FfiSearchMode.EXACT to "Persis",
                    FfiSearchMode.REGEX to "Regex",
                ).forEach { (mode, label) ->
                    FilterChip(
                        selected = state.filter.searchMode == mode,
                        onClick = { vm.updateFilter { it.copy(searchMode = mode) } },
                        shape = ControlShape,
                        label = { Text(label, maxLines = 1, softWrap = false) },
                    )
                }
            }

            state.regexError?.let { NoticeBanner(it, isError = true) }
            state.error?.let { NoticeBanner(it, isError = true) }
            state.message?.let { NoticeBanner(it, isError = false) }

            if (state.loading) {
                LinearProgressIndicator(
                    modifier = Modifier.fillMaxWidth(),
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                )
            }
        }

        // Paginated list
        LazyColumn(
            state = listState,
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp),
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            state.filteredPreview?.let { prev ->
                if (state.hasActiveFilter && prev.total > 0uL) {
                    item(key = "filtered_actions") {
                        SectionCard(
                            borderColor = MaterialTheme.colorScheme.primary.copy(alpha = 0.45f),
                            contentPadding = PaddingValues(12.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Text(
                                "Hasil filter: ${formatCount(prev.total)} entri (${formatCount(prev.editedCount)} diedit manual, ~${formatCount(prev.estTokensIn)}/${formatCount(prev.estTokensOut)} tok)",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                TwoTapConfirmButton(
                                    label = "Terjemah ulang",
                                    confirmLabel = "Yakin mulai?",
                                    enabled = !isRunning,
                                    onConfirm = {
                                        onRequestNotifPermission()
                                        vm.startRetranslateFiltered(context)
                                    },
                                    modifier = Modifier.weight(1f),
                                )
                                TwoTapConfirmButton(
                                    label = "Tandai ulang",
                                    confirmLabel = "Yakin tandai?",
                                    outlined = true,
                                    onConfirm = vm::markRetranslateFiltered,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                    }
                }
            }

            items(state.items, key = { it.id }) { entry ->
                EntryCard(
                    entry = entry,
                    onOpen = { onOpenFocus(entry.id) },
                    onCutRiskTap = { tip -> cutRiskTooltip = tip },
                )
            }
            item { Spacer(modifier = Modifier.height(6.dp)) }
        }

        // Pagination footer
        HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline)
        Surface(color = MaterialTheme.colorScheme.surface, tonalElevation = 0.dp, modifier = Modifier.fillMaxWidth()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedButton(
                    onClick = { vm.goToPage(state.page - 1) },
                    enabled = state.page > 0,
                    shape = ControlShape,
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                    modifier = Modifier.heightIn(min = 42.dp),
                ) {
                    Text("Sebelumnya", maxLines = 1, softWrap = false)
                }
                Text(
                    "Hal ${state.page + 1} / $totalPages",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    softWrap = false,
                )
                OutlinedButton(
                    onClick = { vm.goToPage(state.page + 1) },
                    enabled = state.page + 1 < totalPages,
                    shape = ControlShape,
                    contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                    modifier = Modifier.heightIn(min = 42.dp),
                ) {
                    Text("Berikutnya", maxLines = 1, softWrap = false)
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun EntryCard(
    entry: FfiEntrySummary,
    onOpen: () -> Unit,
    onCutRiskTap: (String) -> Unit,
) {
    val edge = statusEdgeColor(entry.status)
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onOpen),
        shape = CardShape,
        color = MaterialTheme.colorScheme.surface,
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
    ) {
        Row(modifier = Modifier.height(IntrinsicSize.Min)) {
            Box(
                modifier = Modifier
                    .width(4.dp)
                    .fillMaxHeight()
                    .background(edge),
            )
            Column(
                modifier = Modifier
                    .weight(1f)
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "${entry.category} · ${entry.file}",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f).padding(end = 8.dp),
                    )
                    Text(
                        entry.status,
                        style = MaterialTheme.typography.labelSmall.copy(fontWeight = FontWeight.Medium),
                        color = edge,
                        maxLines = 1,
                        softWrap = false,
                    )
                }
                if (entry.speaker.isNotBlank()) {
                    Text(
                        entry.speaker,
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.primary,
                    )
                }
                Text(
                    entry.original,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    entry.translation.ifBlank { "(belum ada terjemahan)" },
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (entry.translation.isBlank()) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                if (entry.error.isNotBlank()) {
                    Text(
                        entry.error,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                val hasBadges = entry.longLine || entry.codeDiff || entry.cutRisk != null || entry.reviewed || entry.checkLater
                if (hasBadges) {
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                        modifier = Modifier.padding(top = 2.dp),
                    ) {
                        if (entry.longLine) {
                            StatusBadge(text = "baris panjang", color = MaterialTheme.colorScheme.tertiary)
                        }
                        if (entry.codeDiff) {
                            StatusBadge(text = "kode berubah", color = MaterialTheme.colorScheme.error)
                        }
                        entry.cutRisk?.let { cr ->
                            Box(
                                modifier = Modifier
                                    .clip(BadgeShape)
                                    .clickable { onCutRiskTap(cr) },
                            ) {
                                StatusBadge(text = "Mungkin terpotong", color = MaterialTheme.colorScheme.error)
                            }
                        }
                        if (entry.reviewed) {
                            StatusBadge(text = "Sudah dicek", color = MaterialTheme.colorScheme.primary)
                        }
                        if (entry.checkLater) {
                            StatusBadge(text = "Cek nanti", color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
    }
}
