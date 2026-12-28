package id.rpgtl.app.ui.translate

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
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
import java.util.Locale

@Composable
fun TranslateScreen(
    onRequestNotifPermission: () -> Unit = {},
    vm: TranslateViewModel = viewModel(),
) {
    val state by vm.state.collectAsState()
    val context = LocalContext.current
    val app = context.applicationContext as RpgtlApp
    val jobState by app.coordinator.state.collectAsState()
    val activePid by app.activeProjectIdFlow.collectAsState()

    LaunchedEffect(activePid, jobState is JobUiState.Finished, jobState is JobUiState.QuotaPaused) {
        vm.refresh()
    }

    val isRunning = jobState is JobUiState.Running || jobState is JobUiState.Pausing

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Translate", style = MaterialTheme.typography.headlineSmall)

        val proj = state.project
        if (proj == null) {
            Card(modifier = Modifier.fillMaxWidth()) {
                Text(
                    "Pilih atau impor proyek terlebih dahulu di tab Proyek.",
                    modifier = Modifier.padding(16.dp),
                )
            }
            return@Column
        }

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

        // Backup reminder card
        if (state.remindBackup) {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        "Sudah ${state.doneCount} teks selesai. Disarankan buat cadangan di tab Proyek.",
                        modifier = Modifier.weight(1f),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    TextButton(onClick = vm::snoozeBackupReminder) {
                        Text("Tunda 1 hari")
                    }
                }
            }
        }

        // Live Job Status Card
        LiveJobStatusCard(jobState)

        // Target Language
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Proyek: ${proj.id} (${proj.engine})", style = MaterialTheme.typography.titleMedium)
                Text("Bahasa target:", style = MaterialTheme.typography.labelMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = proj.tgt == "id",
                        onClick = { vm.setTarget("id") },
                        enabled = !isRunning,
                        label = { Text("Indonesia (id)") },
                    )
                    FilterChip(
                        selected = proj.tgt == "en",
                        onClick = { vm.setTarget("en") },
                        enabled = !isRunning,
                        label = { Text("Inggris (en)") },
                    )
                }
            }
        }

        // Categories
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("Kategori", style = MaterialTheme.typography.titleMedium)
                    Row {
                        TextButton(onClick = vm::selectAllCategories, enabled = !isRunning) {
                            Text("Pilih semua")
                        }
                        TextButton(onClick = vm::clearCategories, enabled = !isRunning) {
                            Text("Kosongkan")
                        }
                    }
                }
                state.categories.forEach { cat ->
                    val checked = cat.category in state.selectedCats
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable(enabled = !isRunning) { vm.toggleCategory(cat.category) }
                            .padding(vertical = 2.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(
                            checked = checked,
                            onCheckedChange = { vm.toggleCategory(cat.category) },
                            enabled = !isRunning,
                        )
                        Text(cat.category, modifier = Modifier.weight(1f))
                        Text(
                            "${cat.done}/${cat.active}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }

        // Cost Estimate
        state.estimate?.let { est ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("Estimasi Biaya & Batch", style = MaterialTheme.typography.titleMedium)
                    Text("Teks unik tersisa: ${est.items} · Perkiraan batch: ${est.batches} (ukuran ${est.batchSize})")
                    Text("Token masuk/keluar: ~${est.tokensIn} / ~${est.tokensOut}")
                    val costText = est.cost?.let { String.format(Locale.US, "Perkiraan biaya: $%.4f", it) }
                        ?: "Isi harga token di Pengaturan untuk melihat estimasi biaya."
                    Text(costText, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }

        // Start / Pause bar
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = {
                    onRequestNotifPermission()
                    vm.startTranslation(context)
                },
                enabled = !isRunning && !state.busy,
                modifier = Modifier.weight(1f),
            ) {
                Text(if (state.doneCount > 0) "Lanjutkan" else "Mulai")
            }
            OutlinedButton(
                onClick = { vm.pauseTranslation(context) },
                enabled = jobState is JobUiState.Running,
                modifier = Modifier.weight(1f),
            ) {
                Text("Jeda")
            }
        }

        // Utilities: Periksa hasil & Kembalikan ke teks asli
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Pemeliharaan Hasil", style = MaterialTheme.typography.titleMedium)
                OutlinedButton(
                    onClick = vm::scanDoneEntries,
                    enabled = !isRunning && !state.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Periksa hasil")
                }
                TwoTapConfirmButton(
                    label = "Kembalikan kategori terpilih ke teks asli",
                    confirmLabel = "Yakin reset kategori terpilih?",
                    destructive = true,
                    outlined = true,
                    enabled = !isRunning && !state.busy && state.selectedCats.isNotEmpty(),
                    onConfirm = vm::resetSelectedCategories,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

        Spacer(modifier = Modifier.height(12.dp))
    }
}

@Composable
private fun LiveJobStatusCard(jobState: JobUiState) {
    when (jobState) {
        JobUiState.Idle -> {}
        is JobUiState.Running -> {
            val pct = if (jobState.total > 0L) (jobState.done.toFloat() / jobState.total.toFloat()).coerceIn(0f, 1f) else 0f
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Sedang berjalan (${jobState.projectId}) — ${jobState.phase.ifBlank { "memproses" }}", style = MaterialTheme.typography.titleSmall)
                    LinearProgressIndicator(progress = { pct }, modifier = Modifier.fillMaxWidth())
                    val eta = jobState.etaSec?.let { " · ETA ${it}d" } ?: ""
                    Text("${jobState.done}/${jobState.total} (${(pct * 100).toInt()}%) · ${jobState.elapsedSec}d$eta")
                    Text(
                        "Batch aktif: ${jobState.activeBatches} · Token: ${jobState.tokensIn} in / ${jobState.tokensOut} out",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (jobState.waitMsg.isNotBlank()) {
                        Text(jobState.waitMsg, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                    if (jobState.thinkingWarn) {
                        Text(
                            "Output token jauh melebihi perkiraan. Pertimbangkan aktifkan toggle Cepat (nonaktifkan reasoning) untuk model ini.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                }
            }
        }
        is JobUiState.Pausing -> {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Menjeda dan menyimpan progres...")
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
            }
        }
        is JobUiState.QuotaPaused -> {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
            ) {
                Text(
                    "Dijeda otomatis karena batas waktu latar belakang Android 15 (dataSync 6 jam/24 jam). Progres tersimpan (${jobState.summary.done} selesai). Tekan Lanjutkan untuk meneruskan.",
                    modifier = Modifier.padding(14.dp),
                    color = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }
        is JobUiState.Finished -> {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer),
            ) {
                val s = jobState.summary
                val label = if (s.stopped) "Dijeda" else "Selesai"
                Text(
                    "$label — ${s.done} selesai · ${s.cached} dari cache · ${s.error} error · Token ${s.tokensIn}/${s.tokensOut}",
                    modifier = Modifier.padding(14.dp),
                    color = MaterialTheme.colorScheme.onPrimaryContainer,
                )
            }
        }
        is JobUiState.Failed -> {
            Card(
                modifier = Modifier.fillMaxWidth(),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
            ) {
                Text(
                    "Berhenti: ${jobState.message}",
                    modifier = Modifier.padding(14.dp),
                    color = MaterialTheme.colorScheme.onErrorContainer,
                )
            }
        }
    }
}
