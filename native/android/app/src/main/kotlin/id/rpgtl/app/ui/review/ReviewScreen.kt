package id.rpgtl.app.ui.review

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.ui.common.TwoTapConfirmButton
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
    val isRunning = jobState is id.rpgtl.app.service.JobUiState.Running ||
        jobState is id.rpgtl.app.service.JobUiState.Pausing
    val listState = rememberLazyListState()

    var showFilterSheet by remember { mutableStateOf(false) }
    var showBulkReplace by remember { mutableStateOf(false) }
    var cutRiskTooltip by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(activePid, jobState is id.rpgtl.app.service.JobUiState.Finished, jobState is id.rpgtl.app.service.JobUiState.QuotaPaused) {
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
                        "Berlaku untuk hasil filter aktif (${state.total} entri). Kode escape game tidak akan disentuh.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    OutlinedTextField(
                        value = findTxt,
                        onValueChange = { findTxt = it },
                        label = { Text("Cari") },
                        singleLine = true,
                    )
                    OutlinedTextField(
                        value = replaceTxt,
                        onValueChange = { replaceTxt = it },
                        label = { Text("Ganti menjadi") },
                        singleLine = true,
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(checked = caseSensitive, onCheckedChange = { caseSensitive = it })
                        Text("Peka huruf besar/kecil")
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
        ModalBottomSheet(onDismissRequest = { showFilterSheet = false }) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState())
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Filter Review", style = MaterialTheme.typography.titleMedium)

                Text("Status", style = MaterialTheme.typography.labelMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
                            label = { Text(label) },
                        )
                    }
                }

                Text("Masalah / Pemeriksaan", style = MaterialTheme.typography.labelMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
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
                            label = { Text(label) },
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
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("Reset Filter")
                    }
                    Button(
                        onClick = { showFilterSheet = false },
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("Tutup")
                    }
                }
                Spacer(modifier = Modifier.height(16.dp))
            }
        }
    }

    if (state.projectId == null) {
        Column(modifier = Modifier.fillMaxSize().padding(14.dp)) {
            Text("Review", style = MaterialTheme.typography.headlineSmall)
            Spacer(modifier = Modifier.height(12.dp))
            Card(modifier = Modifier.fillMaxWidth()) {
                Text("Pilih proyek terlebih dahulu di tab Proyek.", modifier = Modifier.padding(16.dp))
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
                .padding(horizontal = 14.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("Review (${state.total})", style = MaterialTheme.typography.headlineSmall)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedButton(onClick = { showBulkReplace = true }) { Text("Ganti") }
                    Button(onClick = { showFilterSheet = true }) { Text("Filter") }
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
                        label = { Text("Semua") },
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
                            label = { Text("${c.category} $pct%") },
                        )
                    }
                }
            }

            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                OutlinedTextField(
                    value = state.filter.search,
                    onValueChange = vm::updateSearchText,
                    label = { Text("Cari teks / pembicara / file") },
                    singleLine = true,
                    isError = state.regexError != null,
                    modifier = Modifier.weight(1f),
                )
                Button(onClick = vm::applySearch) { Text("Cari") }
            }

            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf(
                    FfiSearchMode.LOOSE to "Longgar",
                    FfiSearchMode.EXACT to "Persis",
                    FfiSearchMode.REGEX to "Regex",
                ).forEach { (mode, label) ->
                    FilterChip(
                        selected = state.filter.searchMode == mode,
                        onClick = { vm.updateFilter { it.copy(searchMode = mode) } },
                        label = { Text(label) },
                    )
                }
            }

            state.regexError?.let { err ->
                Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
            state.error?.let { err ->
                Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
            state.message?.let { msg ->
                Text(msg, color = MaterialTheme.colorScheme.primary, style = MaterialTheme.typography.bodySmall)
            }

            if (state.loading) {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }
        }

        // Paginated list
        LazyColumn(
            state = listState,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .padding(horizontal = 14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            state.filteredPreview?.let { prev ->
                if (state.hasActiveFilter && prev.total > 0uL) {
                    item(key = "filtered_actions") {
                        Card(
                            modifier = Modifier.fillMaxWidth(),
                            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer),
                        ) {
                            Column(modifier = Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(
                                    "Aksi untuk hasil filter: ${prev.total} entri (${prev.editedCount} diedit manual, ~${prev.estTokensIn}/${prev.estTokensOut} tok)",
                                    style = MaterialTheme.typography.bodySmall,
                                )
                                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    TwoTapConfirmButton(
                                        label = "Terjemah ulang sekarang",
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
        Surface(tonalElevation = 2.dp, modifier = Modifier.fillMaxWidth()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 14.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlinedButton(
                    onClick = { vm.goToPage(state.page - 1) },
                    enabled = state.page > 0,
                ) {
                    Text("Sebelumnya")
                }
                Text("Hal ${state.page + 1} / $totalPages", style = MaterialTheme.typography.bodySmall)
                OutlinedButton(
                    onClick = { vm.goToPage(state.page + 1) },
                    enabled = state.page + 1 < totalPages,
                ) {
                    Text("Berikutnya")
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
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onOpen),
    ) {
        Row(modifier = Modifier.height(IntrinsicSize.Min)) {
            Box(
                modifier = Modifier
                    .width(5.dp)
                    .fillMaxHeight()
                    .background(edge),
            )
            Column(
                modifier = Modifier
                    .weight(1f)
                    .padding(12.dp),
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
                        modifier = Modifier.weight(1f),
                    )
                    Text(entry.status, style = MaterialTheme.typography.labelSmall, color = edge)
                }
                if (entry.speaker.isNotBlank()) {
                    Text(entry.speaker, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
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
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                if (entry.error.isNotBlank()) {
                    Text(entry.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (entry.longLine) {
                        AssistChip(onClick = {}, label = { Text("baris panjang") })
                    }
                    if (entry.codeDiff) {
                        AssistChip(onClick = {}, label = { Text("kode berubah") })
                    }
                    entry.cutRisk?.let { cr ->
                        AssistChip(
                            onClick = { onCutRiskTap(cr) },
                            label = { Text("Mungkin terpotong") },
                        )
                    }
                    if (entry.reviewed) {
                        AssistChip(onClick = {}, label = { Text("Sudah dicek") })
                    }
                    if (entry.checkLater) {
                        AssistChip(onClick = {}, label = { Text("Cek nanti") })
                    }
                }
            }
        }
    }
}
