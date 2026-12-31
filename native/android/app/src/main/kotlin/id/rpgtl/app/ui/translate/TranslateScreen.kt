package id.rpgtl.app.ui.translate

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.service.JobUiState
import id.rpgtl.app.service.TranslationCoordinator
import id.rpgtl.app.ui.common.CompactButtonPadding
import id.rpgtl.app.ui.common.NoticeBanner
import id.rpgtl.app.ui.common.SectionCard
import id.rpgtl.app.ui.common.StatusBadge
import id.rpgtl.app.ui.common.TwoTapConfirmButton
import id.rpgtl.app.ui.common.formatCount
import id.rpgtl.app.ui.common.formatDurationId
import id.rpgtl.app.ui.theme.ControlShape
import java.util.Locale

@Composable
fun TranslateScreen(
    onRequestNotifPermission: () -> Unit = {},
    vm: TranslateViewModel = viewModel(),
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val app = context.applicationContext as RpgtlApp
    val isRunning by app.coordinator.isRunningFlow.collectAsStateWithLifecycle()
    val terminalEvent by app.coordinator.terminalEventFlow.collectAsStateWithLifecycle()
    val activePid by app.activeProjectIdFlow.collectAsStateWithLifecycle()

    LaunchedEffect(activePid, terminalEvent) {
        vm.refresh()
    }

    val proj = state.project

    if (proj == null) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = "Translate",
                style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.SemiBold),
            )
            SectionCard {
                Text(
                    "Pilih atau impor proyek terlebih dahulu di tab Proyek.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        return
    }

    Column(modifier = Modifier.fillMaxSize()) {
        // Scrollable content area
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = "Translate",
                    style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.SemiBold),
                )
                StatusBadge(text = "${proj.id} · ${proj.engine}", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }

            state.error?.let { NoticeBanner(it, isError = true) }
            state.message?.let { NoticeBanner(it, isError = false) }

            if (state.remindBackup) {
                SectionCard(borderColor = MaterialTheme.colorScheme.tertiary.copy(alpha = 0.5f)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text(
                            "Sudah ${formatCount(state.doneCount.toLong())} teks selesai. Disarankan buat cadangan di tab Proyek.",
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodySmall,
                        )
                        TextButton(onClick = vm::snoozeBackupReminder, shape = ControlShape) {
                            Text("Tunda 1 hari", maxLines = 1, softWrap = false)
                        }
                    }
                }
            }

            LiveJobStatusCard(app.coordinator)

            // Target language card
            SectionCard(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Bahasa target", style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(
                        selected = proj.tgt == "id",
                        onClick = { vm.setTarget("id") },
                        enabled = !isRunning,
                        shape = ControlShape,
                        label = { Text("Indonesia (id)", maxLines = 1, softWrap = false) },
                    )
                    FilterChip(
                        selected = proj.tgt == "en",
                        onClick = { vm.setTarget("en") },
                        enabled = !isRunning,
                        shape = ControlShape,
                        label = { Text("Inggris (en)", maxLines = 1, softWrap = false) },
                    )
                }
            }

            // Categories card with clean dividers
            SectionCard(
                contentPadding = PaddingValues(top = 12.dp, bottom = 8.dp, start = 16.dp, end = 16.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Kategori (${state.selectedCats.size}/${state.categories.size})",
                        style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold),
                    )
                    Row {
                        TextButton(
                            onClick = vm::selectAllCategories,
                            enabled = !isRunning,
                            shape = ControlShape,
                        ) {
                            Text("Semua", maxLines = 1, softWrap = false)
                        }
                        TextButton(
                            onClick = vm::clearCategories,
                            enabled = !isRunning,
                            shape = ControlShape,
                        ) {
                            Text("Kosongkan", maxLines = 1, softWrap = false)
                        }
                    }
                }
                state.categories.forEachIndexed { idx, cat ->
                    if (idx > 0) {
                        HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline.copy(alpha = 0.55f))
                    }
                    val checked = cat.category in state.selectedCats
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 44.dp)
                            .clickable(enabled = !isRunning) { vm.toggleCategory(cat.category) },
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(
                            checked = checked,
                            onCheckedChange = { vm.toggleCategory(cat.category) },
                            enabled = !isRunning,
                        )
                        Text(
                            text = cat.category,
                            style = MaterialTheme.typography.bodyMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                        Text(
                            "${formatCount(cat.done)}/${formatCount(cat.active)}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }

            // Maintenance actions
            SectionCard {
                Text("Pemeliharaan Hasil", style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold))
                OutlinedButton(
                    onClick = vm::scanDoneEntries,
                    enabled = !isRunning && !state.busy,
                    shape = ControlShape,
                    contentPadding = CompactButtonPadding,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                ) {
                    Text("Periksa hasil", maxLines = 1, softWrap = false)
                }
                TwoTapConfirmButton(
                    label = "Reset kategori ke teks asli",
                    confirmLabel = "Yakin reset kategori terpilih?",
                    destructive = true,
                    outlined = true,
                    enabled = !isRunning && !state.busy && state.selectedCats.isNotEmpty(),
                    onConfirm = vm::resetSelectedCategories,
                    modifier = Modifier.fillMaxWidth(),
                )
            }

            Spacer(modifier = Modifier.height(6.dp))
        }

        // Pinned action bar so Mulai / Jeda and cost estimate are always visible above bottom nav
        HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline)
        Surface(color = MaterialTheme.colorScheme.surface, tonalElevation = 0.dp) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                state.estimate?.let { est ->
                    val costSuffix = est.cost?.let { String.format(Locale.US, " · ~$%.4f", it) } ?: ""
                    Text(
                        "${formatCount(est.items)} unik · ${formatCount(est.batches)} batch (~${formatCount(est.tokensIn)}/${formatCount(est.tokensOut)} tok)$costSuffix",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = {
                            onRequestNotifPermission()
                            vm.startTranslation(context)
                        },
                        enabled = !isRunning && !state.busy,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 46.dp),
                    ) {
                        Text(
                            if (state.doneCount > 0) "Lanjutkan" else "Mulai",
                            maxLines = 1,
                            softWrap = false,
                        )
                    }
                    OutlinedButton(
                        onClick = { vm.pauseTranslation(context) },
                        enabled = isRunning,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 46.dp),
                    ) {
                        Text("Jeda", maxLines = 1, softWrap = false)
                    }
                }
            }
        }
    }
}

@Composable
private fun LiveJobStatusCard(coordinator: TranslationCoordinator) {
    val jobState = coordinator.state.collectAsStateWithLifecycle().value
    when (jobState) {
        JobUiState.Idle -> {}
        is JobUiState.Running -> {
            val pct = if (jobState.total > 0L) (jobState.done.toFloat() / jobState.total.toFloat()).coerceIn(0f, 1f) else 0f
            SectionCard(borderColor = MaterialTheme.colorScheme.primary.copy(alpha = 0.5f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Berjalan: ${jobState.phase.ifBlank { "memproses" }}",
                        style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold),
                    )
                    StatusBadge(text = "${(pct * 100).toInt()}%", color = MaterialTheme.colorScheme.primary)
                }
                LinearProgressIndicator(
                    progress = { pct },
                    modifier = Modifier.fillMaxWidth(),
                    trackColor = MaterialTheme.colorScheme.surfaceVariant,
                )
                val eta = jobState.etaSec?.let { " · ETA ${formatDurationId(it)}" } ?: ""
                Text(
                    "${formatCount(jobState.done)}/${formatCount(jobState.total)} · ${formatDurationId(jobState.elapsedSec)}$eta",
                    style = MaterialTheme.typography.bodySmall,
                )
                Text(
                    "Batch aktif: ${jobState.activeBatches} · Token: ${formatCount(jobState.tokensIn)} in / ${formatCount(jobState.tokensOut)} out",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (jobState.waitMsg.isNotBlank()) {
                    Text(jobState.waitMsg, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
                if (jobState.thinkingWarn) {
                    Text(
                        "Output token jauh melebihi perkiraan. Pertimbangkan aktifkan Mode cepat OpenRouter di Setelan.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        }
        is JobUiState.Pausing -> {
            SectionCard {
                Text("Menjeda dan menyimpan progres...", style = MaterialTheme.typography.bodyMedium)
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth(), trackColor = MaterialTheme.colorScheme.surfaceVariant)
            }
        }
        is JobUiState.QuotaPaused -> {
            NoticeBanner(
                "Dijeda otomatis karena batas waktu latar belakang Android 15 (dataSync 6 jam/24 jam). Progres tersimpan (${formatCount(jobState.summary.done)} selesai). Tekan Lanjutkan untuk meneruskan.",
                isError = true,
            )
        }
        is JobUiState.Finished -> {
            val s = jobState.summary
            val label = if (s.stopped) "Dijeda" else "Selesai"
            NoticeBanner(
                "$label: ${formatCount(s.done)} selesai · ${formatCount(s.cached)} cache · ${formatCount(s.error)} error · Token ${formatCount(s.tokensIn)}/${formatCount(s.tokensOut)}",
                isError = false,
            )
        }
        is JobUiState.Failed -> {
            NoticeBanner("Berhenti: ${jobState.message}", isError = true)
        }
    }
}
