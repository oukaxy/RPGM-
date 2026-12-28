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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.service.JobUiState
import id.rpgtl.app.ui.common.TwoTapConfirmButton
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
                        "Di perangkat: ${prev.existingDone}/${prev.existingTotal} selesai\n" +
                        "Di cadangan (${prev.backupDate}): ${prev.backupDone}/${prev.backupTotal} selesai\n\n" +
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
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Proyek", style = MaterialTheme.typography.headlineSmall)

        state.error?.let { msg ->
            Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
                Text(msg, modifier = Modifier.padding(12.dp), color = MaterialTheme.colorScheme.onErrorContainer)
            }
        }
        state.message?.let { msg ->
            Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)) {
                Text(msg, modifier = Modifier.padding(12.dp), color = MaterialTheme.colorScheme.onPrimaryContainer)
            }
        }

        if (state.busy) {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(state.progressMsg.ifBlank { "Memproses..." }, style = MaterialTheme.typography.bodyMedium)
                    val total = state.progressTotal
                    if (total > 0) {
                        LinearProgressIndicator(
                            progress = { (state.progressCur.toFloat() / total.toFloat()).coerceIn(0f, 1f) },
                            modifier = Modifier.fillMaxWidth(),
                        )
                    } else {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                    }
                }
            }
        }

        // Import Card
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Impor Game Baru", style = MaterialTheme.typography.titleMedium)
                Text("Bahasa sumber:", style = MaterialTheme.typography.labelMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("auto" to "Otomatis", "ja" to "Jepang", "en" to "Inggris", "all" to "Semua").forEach { (code, label) ->
                        FilterChip(
                            selected = state.srcLang == code,
                            onClick = { vm.setSrcLang(code) },
                            label = { Text(label) },
                        )
                    }
                }
                OutlinedTextField(
                    value = state.allowText,
                    onValueChange = vm::setAllowText,
                    label = { Text("Aturan pluginAllow (opsional)") },
                    modifier = Modifier.fillMaxWidth(),
                    minLines = 2,
                    maxLines = 4,
                )
                Button(
                    onClick = { folderPicker.launch(null) },
                    enabled = !state.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Pilih Folder data / Data")
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { zipPicker.launch(arrayOf("application/zip", "application/octet-stream", "*/*")) },
                        enabled = !state.busy,
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("Impor ZIP")
                    }
                    OutlinedButton(
                        onClick = { rgssPicker.launch(arrayOf("*/*")) },
                        enabled = !state.busy,
                        modifier = Modifier.weight(1f),
                    ) {
                        Text("Game.rgss3a")
                    }
                }
            }
        }

        // Project List
        if (state.projects.isNotEmpty()) {
            Text("Daftar Proyek", style = MaterialTheme.typography.titleMedium)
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
            val detail = activeDetail
            DiagnosticsCard(detail)
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("Cadangan & Pemulihan (v1)", style = MaterialTheme.typography.titleMedium)
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = { backupSavePicker.launch("backup-${detail.id}.zip") },
                            enabled = !state.busy,
                            modifier = Modifier.weight(1f),
                        ) {
                            Text("Buat cadangan")
                        }
                        OutlinedButton(
                            onClick = { restoreOpenPicker.launch(arrayOf("application/zip", "*/*")) },
                            enabled = !state.busy,
                            modifier = Modifier.weight(1f),
                        ) {
                            Text("Pulihkan")
                        }
                    }
                }
            }
        } else {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Belum ada proyek", style = MaterialTheme.typography.titleMedium)
                    Text("Impor folder game MV/MZ/VX Ace, file ZIP, Game.rgss3a, atau pulihkan cadangan.")
                    OutlinedButton(
                        onClick = { restoreOpenPicker.launch(arrayOf("application/zip", "*/*")) },
                        enabled = !state.busy,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("Pulihkan cadangan (.zip)")
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(12.dp))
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
    Card(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = !switchBlocked, onClick = onSelect),
        border = if (isCurrent) BorderStroke(1.5.dp, MaterialTheme.colorScheme.primary) else null,
    ) {
        Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text("${proj.id} (${proj.engine})", style = MaterialTheme.typography.titleSmall)
                if (isCurrent) {
                    AssistChip(onClick = {}, label = { Text("Aktif") })
                }
            }
            Text(
                "${proj.src} → ${proj.tgt} · Selesai $done/${proj.total} · Error ${proj.error} · Dilewati ${proj.skipped}",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            LinearProgressIndicator(
                progress = { (done.toFloat() / total.toFloat()).coerceIn(0f, 1f) },
                modifier = Modifier.fillMaxWidth(),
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
                    TextButton(onClick = onSelect, enabled = !isCurrent) {
                        Text(if (isCurrent) "Dipilih" else "Pilih")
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
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text("Diagnostik Proyek Aktif (${detail.engine})", style = MaterialTheme.typography.titleMedium)
            Text("ID: ${detail.id} · File: ${detail.files} · Total teks: ${detail.total} · Kunci dilewati: ${detail.keySkipped}")
            if (detail.msgPlugins.isNotEmpty()) {
                Text("Plugin message: ${detail.msgPlugins.joinToString(", ")}", style = MaterialTheme.typography.bodySmall)
            }
            if (detail.paramNote.isNotBlank()) {
                Text(detail.paramNote, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            if (detail.broken.isNotEmpty()) {
                Text("File rusak (${detail.broken.size}): ${detail.broken.take(5).joinToString(", ")}", color = MaterialTheme.colorScheme.error)
            }
            detail.scriptsDiag?.let { sd ->
                if (sd.hits > 0u) {
                    Text("Scripts.rvdata2: ${sd.hits} kandidat teks di ${sd.found.size} skrip (dari ${sd.total} total)", style = MaterialTheme.typography.bodySmall)
                }
            }
            if (detail.gaps.isNotEmpty()) {
                Text("Bagian belum tercakup:", style = MaterialTheme.typography.labelMedium)
                detail.gaps.take(4).forEach { g ->
                    Text("• ${g.kind}: ${g.count}x", style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
