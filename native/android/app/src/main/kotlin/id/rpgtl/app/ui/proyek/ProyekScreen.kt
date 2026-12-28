package id.rpgtl.app.ui.proyek

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.service.JobUiState
import id.rpgtl.app.ui.common.CompactButtonPadding
import id.rpgtl.app.ui.common.KeyValueRow
import id.rpgtl.app.ui.common.NoticeBanner
import id.rpgtl.app.ui.common.SectionCard
import id.rpgtl.app.ui.common.StatusBadge
import id.rpgtl.app.ui.common.TwoTapConfirmButton
import id.rpgtl.app.ui.common.formatCount
import id.rpgtl.app.ui.theme.CardShape
import id.rpgtl.app.ui.theme.ControlShape
import uniffi.rpgtl_core.FfiProjectDetail
import uniffi.rpgtl_core.FfiProjectSummary

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ProyekScreen(
    vm: ProyekViewModel = viewModel(),
) {
    val state by vm.state.collectAsState()
    val app = LocalContext.current.applicationContext as RpgtlApp
    val jobState by app.coordinator.state.collectAsState()
    val activePid by app.activeProjectIdFlow.collectAsState()

    LaunchedEffect(activePid, jobState is JobUiState.Finished, jobState is JobUiState.QuotaPaused) {
        vm.refresh()
    }

    val runningPid = when (val s = jobState) {
        is JobUiState.Running -> s.projectId
        is JobUiState.Pausing -> s.projectId
        else -> null
    }

    val folderPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        uri?.let(vm::importFolder)
    }
    val zipPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let(vm::importZip)
    }
    val rgssPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let(vm::importRgss3a)
    }
    val langPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) vm.importLangFiles(uris)
    }
    val backupSavePicker = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        uri?.let(vm::exportBackup)
    }
    val restoreOpenPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let(vm::stageBackupForRestore)
    }

    state.restorePreview?.let { prev ->
        val blockedByRun = runningPid == prev.projectId
        AlertDialog(
            onDismissRequest = vm::cancelRestorePreview,
            title = { Text("Proyek sudah ada") },
            text = {
                val warn = if (blockedByRun) "\n\nJeda terjemahan proyek ini dulu sebelum menimpa." else ""
                Text(
                    "ID proyek ${prev.projectId} (${prev.engine}) sudah ada di perangkat.\n\n" +
                        "Di perangkat: ${formatCount(prev.existingDone)}/${formatCount(prev.existingTotal)} selesai\n" +
                        "Di cadangan (${prev.backupDate}): ${formatCount(prev.backupDone)}/${formatCount(prev.backupTotal)} selesai\n\n" +
                        "Timpa proyek di perangkat dengan isi cadangan?$warn",
                )
            },
            confirmButton = {
                TwoTapConfirmButton(
                    label = "Timpa",
                    confirmLabel = "Yakin timpa?",
                    destructive = true,
                    enabled = !blockedByRun,
                    onConfirm = vm::confirmOverwriteRestore,
                )
            },
            dismissButton = {
                TextButton(onClick = vm::cancelRestorePreview) {
                    Text("Batal")
                }
            },
        )
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = "Proyek",
            style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.SemiBold),
        )

        state.error?.let { NoticeBanner(it, isError = true) }
        state.message?.let { NoticeBanner(it, isError = false) }

        if (state.busy) {
            SectionCard {
                Text(state.progressMsg.ifBlank { "Memproses..." }, style = MaterialTheme.typography.bodyMedium)
                val total = state.progressTotal
                if (total > 0) {
                    LinearProgressIndicator(
                        progress = { (state.progressCur.toFloat() / total.toFloat()).coerceIn(0f, 1f) },
                        modifier = Modifier.fillMaxWidth(),
                        trackColor = MaterialTheme.colorScheme.surfaceVariant,
                    )
                } else {
                    LinearProgressIndicator(
                        modifier = Modifier.fillMaxWidth(),
                        trackColor = MaterialTheme.colorScheme.surfaceVariant,
                    )
                }
            }
        }

        // Import Card
        SectionCard {
            Text("Impor Game Baru", style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
            Text("Bahasa sumber", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                listOf("auto" to "Otomatis", "ja" to "Jepang", "zh" to "China", "en" to "Inggris", "all" to "Semua").forEach { (code, label) ->
                    FilterChip(
                        selected = state.srcLang == code,
                        onClick = { vm.setSrcLang(code) },
                        shape = ControlShape,
                        label = { Text(label, maxLines = 1, softWrap = false) },
                    )
                }
            }
            OutlinedTextField(
                value = state.allowText,
                onValueChange = vm::setAllowText,
                placeholder = { Text("Aturan pluginAllow (opsional)") },
                shape = ControlShape,
                modifier = Modifier.fillMaxWidth(),
                minLines = 2,
                maxLines = 4,
            )
            Button(
                onClick = { folderPicker.launch(null) },
                enabled = !state.busy,
                shape = ControlShape,
                contentPadding = CompactButtonPadding,
                modifier = Modifier.fillMaxWidth().heightIn(min = 46.dp),
            ) {
                Text("Pilih Folder data / Data", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            }
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(
                    onClick = { zipPicker.launch(arrayOf("application/zip", "application/octet-stream", "*/*")) },
                    enabled = !state.busy,
                    shape = ControlShape,
                    contentPadding = CompactButtonPadding,
                    modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                ) {
                    Text("Impor ZIP", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                }
                OutlinedButton(
                    onClick = { rgssPicker.launch(arrayOf("*/*")) },
                    enabled = !state.busy,
                    shape = ControlShape,
                    contentPadding = CompactButtonPadding,
                    modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                ) {
                    Text("Game.rgss3a", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                }
            }
            OutlinedButton(
                onClick = { langPicker.launch(arrayOf("application/json", "text/plain", "*/*")) },
                enabled = !state.busy,
                shape = ControlShape,
                contentPadding = CompactButtonPadding,
                modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
            ) {
                Text("Impor File Bahasa (.json)", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
            }
        }

        // Project List
        if (state.projects.isNotEmpty()) {
            Text(
                text = "Daftar Proyek",
                style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
                modifier = Modifier.padding(top = 4.dp),
            )
            state.projects.forEach { proj ->
                val isCurrent = state.activeDetail?.id == proj.id
                val isRunningThis = runningPid == proj.id
                val switchBlocked = runningPid != null && runningPid != proj.id
                ProjectRowCard(
                    proj = proj,
                    isCurrent = isCurrent,
                    isRunningThis = isRunningThis,
                    switchBlocked = switchBlocked,
                    onSelect = { vm.selectProject(proj.id) },
                    onDelete = { vm.deleteProject(proj.id) },
                )
            }
        }

        // Active Diagnostics & Backup
        val activeDetail = state.activeDetail
        if (activeDetail != null) {
            DiagnosticsCard(activeDetail)
            SectionCard {
                Text("Cadangan & Pemulihan (v1)", style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = { backupSavePicker.launch("backup-${activeDetail.id}.zip") },
                        enabled = !state.busy,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text("Buat cadangan", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                    }
                    OutlinedButton(
                        onClick = { restoreOpenPicker.launch(arrayOf("application/zip", "*/*")) },
                        enabled = !state.busy,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text("Pulihkan", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        } else {
            SectionCard {
                Text("Belum ada proyek", style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
                Text(
                    "Impor folder game MV/MZ/VX Ace, file ZIP, Game.rgss3a, file bahasa .json, atau pulihkan cadangan.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedButton(
                    onClick = { restoreOpenPicker.launch(arrayOf("application/zip", "*/*")) },
                    enabled = !state.busy,
                    shape = ControlShape,
                    contentPadding = CompactButtonPadding,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                ) {
                    Text("Pulihkan cadangan (.zip)", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                }
            }
        }

        Spacer(modifier = Modifier.height(8.dp))
    }
}

@Composable
private fun ProjectRowCard(
    proj: FfiProjectSummary,
    isCurrent: Boolean,
    isRunningThis: Boolean,
    switchBlocked: Boolean,
    onSelect: () -> Unit,
    onDelete: () -> Unit,
) {
    val total = proj.total.toLong().coerceAtLeast(1L)
    val done = proj.done.toLong()
    val border = if (isCurrent) {
        BorderStroke(1.5.dp, MaterialTheme.colorScheme.primary)
    } else {
        BorderStroke(1.dp, MaterialTheme.colorScheme.outline)
    }
    Surface(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = !switchBlocked, onClick = onSelect),
        shape = CardShape,
        color = MaterialTheme.colorScheme.surface,
        border = border,
    ) {
        Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        "${proj.id}",
                        style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold),
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        "${proj.engine} · ${proj.src} ke ${proj.tgt}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (isCurrent) {
                    StatusBadge(text = "Aktif", color = MaterialTheme.colorScheme.primary)
                }
            }
            LinearProgressIndicator(
                progress = { (done.toFloat() / total.toFloat()).coerceIn(0f, 1f) },
                modifier = Modifier.fillMaxWidth(),
                trackColor = MaterialTheme.colorScheme.surfaceVariant,
            )
            Text(
                "Selesai ${formatCount(done)}/${formatCount(proj.total)} · Error ${formatCount(proj.error)} · Dilewati ${formatCount(proj.skipped)}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (isRunningThis || switchBlocked) {
                    Text(
                        "Jeda terjemahan dulu",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                } else {
                    TextButton(
                        onClick = onSelect,
                        enabled = !isCurrent,
                        shape = ControlShape,
                    ) {
                        Text(if (isCurrent) "Dipilih" else "Pilih", maxLines = 1, softWrap = false)
                    }
                }
                TwoTapConfirmButton(
                    label = "Hapus",
                    confirmLabel = "Yakin hapus?",
                    outlined = true,
                    destructive = true,
                    enabled = !isRunningThis,
                    confirmKey = "del_${proj.id}",
                    onConfirm = onDelete,
                )
            }
        }
    }
}

@Composable
private fun DiagnosticsCard(detail: FfiProjectDetail) {
    SectionCard(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "Diagnostik Proyek Aktif",
                style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
            )
            StatusBadge(text = detail.engine, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Column(modifier = Modifier.weight(1f)) {
                Text("File", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(formatCount(detail.files), style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
            }
            Column(modifier = Modifier.weight(1f)) {
                Text("Total teks", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(formatCount(detail.total), style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
            }
            Column(modifier = Modifier.weight(1f)) {
                Text("Dilewati", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(formatCount(detail.keySkipped), style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
            }
        }
        if (detail.msgPlugins.isNotEmpty()) {
            Text("Plugin message: ${detail.msgPlugins.joinToString(", ")}", style = MaterialTheme.typography.bodySmall)
        }
        if (detail.paramNote.isNotBlank()) {
            Text(detail.paramNote, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (detail.broken.isNotEmpty()) {
            Text(
                "File rusak (${detail.broken.size}): ${detail.broken.take(5).joinToString(", ")}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
            )
        }
        detail.scriptsDiag?.let { sd ->
            if (sd.hits > 0u) {
                Text(
                    "Scripts.rvdata2: ${formatCount(sd.hits)} kandidat teks di ${sd.found.size} skrip (dari ${formatCount(sd.total)} total)",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (detail.gaps.isNotEmpty()) {
            HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline)
            Text("Bagian belum tercakup", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            detail.gaps.take(4).forEach { g ->
                KeyValueRow(label = g.kind, value = "${formatCount(g.count)}x")
            }
        }
    }
}
