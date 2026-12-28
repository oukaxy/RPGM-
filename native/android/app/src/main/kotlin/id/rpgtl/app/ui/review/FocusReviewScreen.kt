package id.rpgtl.app.ui.review

import androidx.activity.compose.BackHandler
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
import androidx.compose.material3.Checkbox
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.unit.dp
import id.rpgtl.app.ui.common.TwoTapConfirmButton
import uniffi.rpgtl_core.FfiNeighborDirection

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun FocusReviewScreen(
    entryId: Long,
    vm: ReviewViewModel,
    onNavigateEntry: (Long) -> Unit,
    onBack: () -> Unit,
) {
    val state by vm.state.collectAsState()
    var showContext by remember { mutableStateOf(false) }
    var cutRiskTip by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(entryId) {
        vm.loadFocusEntry(entryId)
    }

    BackHandler {
        vm.flushDirtyAndBack(onBack)
    }

    cutRiskTip?.let { tip ->
        AlertDialog(
            onDismissRequest = { cutRiskTip = null },
            title = { Text("Mungkin terpotong") },
            text = { Text(tip) },
            confirmButton = { TextButton(onClick = { cutRiskTip = null }) { Text("Tutup") } },
        )
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = { vm.flushDirtyAndBack(onBack) }) {
                Text("← Kembali")
            }
            Text("Fokus Review #$entryId", style = MaterialTheme.typography.titleMedium)
            Spacer(modifier = Modifier.height(1.dp))
        }

        if (state.focusBusy) {
            LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
        }
        state.focusError?.let { err ->
            Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
                Text(err, modifier = Modifier.padding(12.dp), color = MaterialTheme.colorScheme.onErrorContainer)
            }
        }
        state.focusMessage?.let { msg ->
            Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)) {
                Text(msg, modifier = Modifier.padding(12.dp), color = MaterialTheme.colorScheme.onPrimaryContainer)
            }
        }

        val detail = state.focusDetail ?: return@Column

        // Original & meta card
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    "${detail.category} · ${detail.file} · status: ${detail.status}",
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (detail.speaker.isNotBlank()) {
                    Text("Pembicara: ${detail.speaker}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                }
                Text("Teks asli:", style = MaterialTheme.typography.labelMedium)
                Text(detail.original, style = MaterialTheme.typography.bodyLarge)
                if (detail.error.isNotBlank()) {
                    Text(detail.error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    if (detail.longLine) AssistChip(onClick = {}, label = { Text("baris panjang") })
                    if (detail.codeDiff) AssistChip(onClick = {}, label = { Text("kode berubah") })
                    detail.cutRisk?.let { cr ->
                        AssistChip(onClick = { cutRiskTip = cr }, label = { Text("Mungkin terpotong") })
                    }
                }
            }
        }

        // Translation Editor
        OutlinedTextField(
            value = state.focusDraft,
            onValueChange = vm::updateFocusDraft,
            label = { Text("Terjemahan") },
            modifier = Modifier.fillMaxWidth(),
            minLines = 4,
            maxLines = 10,
        )

        // Flags
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = state.focusReviewed, onCheckedChange = vm::setFocusReviewed)
                    Text("Sudah dicek")
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = state.focusCheckLater, onCheckedChange = vm::setFocusCheckLater)
                    Text("Cek nanti")
                }
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = state.focusSkipped, onCheckedChange = vm::setFocusSkipped)
                    Text("Jangan diterjemahkan (lewati)")
                }
            }
        }

        // Apply to same original
        state.focusSameCount?.let { same ->
            if (same.count > 0uL) {
                val warn = if (same.editedCount > 0uL) " (${same.editedCount} diedit manual)" else ""
                TwoTapConfirmButton(
                    label = "Terapkan ke ${same.count} teks lain yang sama$warn",
                    confirmLabel = "Yakin terapkan ke ${same.count} entri?",
                    outlined = true,
                    onConfirm = vm::applyToSameOriginal,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

        // Save + Retranslate
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = { vm.saveFocusEdit() },
                enabled = !state.focusBusy,
                modifier = Modifier.weight(1f),
            ) {
                Text("Simpan")
            }
            OutlinedButton(
                onClick = vm::retranslateFocusEntry,
                enabled = !state.focusBusy,
                modifier = Modifier.weight(1f),
            ) {
                Text("Terjemah ulang")
            }
        }

        // Prev / Next / Next Error (auto-save dirty changes)
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            OutlinedButton(
                onClick = { vm.navigateNeighbor(FfiNeighborDirection.PREV, onNavigateEntry) },
                enabled = !state.focusBusy,
                modifier = Modifier.weight(1f),
            ) {
                Text("Sebelumnya")
            }
            OutlinedButton(
                onClick = { vm.navigateNeighbor(FfiNeighborDirection.NEXT, onNavigateEntry) },
                enabled = !state.focusBusy,
                modifier = Modifier.weight(1f),
            ) {
                Text("Berikutnya")
            }
        }
        OutlinedButton(
            onClick = { vm.navigateNeighbor(FfiNeighborDirection.NEXT_ERROR, onNavigateEntry) },
            enabled = !state.focusBusy,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text("Error berikutnya")
        }

        // Collapsible context
        if (detail.contextBefore.isNotEmpty()) {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    TextButton(onClick = { showContext = !showContext }) {
                        Text(if (showContext) "Sembunyikan konteks (${detail.contextBefore.size})" else "Tampilkan konteks (${detail.contextBefore.size})")
                    }
                    if (showContext) {
                        detail.contextBefore.forEach { ctx ->
                            Text(ctx.original, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            if (ctx.translation.isNotBlank()) {
                                Text("→ ${ctx.translation}", style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        }

        // Help card: glossary hits + similar translations
        if (detail.glossaryHits.isNotEmpty() || detail.similarRefs.isNotEmpty()) {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Bantuan", style = MaterialTheme.typography.titleSmall)
                    if (detail.glossaryHits.isNotEmpty()) {
                        Text("Glosarium cocok:", style = MaterialTheme.typography.labelMedium)
                        detail.glossaryHits.forEach { g ->
                            Text("• ${g.src} = ${g.dst}", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    if (detail.similarRefs.isNotEmpty()) {
                        Text("Terjemahan serupa:", style = MaterialTheme.typography.labelMedium)
                        detail.similarRefs.forEach { sim ->
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(sim.original, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    Text(sim.translation, style = MaterialTheme.typography.bodySmall)
                                }
                                TextButton(onClick = { vm.updateFocusDraft(sim.translation) }) {
                                    Text("Pakai")
                                }
                            }
                        }
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(16.dp))
    }
}
