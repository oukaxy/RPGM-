package id.rpgtl.app.ui.review

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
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
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import id.rpgtl.app.ui.common.CompactButtonPadding
import id.rpgtl.app.ui.common.NoticeBanner
import id.rpgtl.app.ui.common.SectionCard
import id.rpgtl.app.ui.common.StatusBadge
import id.rpgtl.app.ui.common.TwoTapConfirmButton
import id.rpgtl.app.ui.common.formatCount
import id.rpgtl.app.ui.theme.BadgeShape
import id.rpgtl.app.ui.theme.ControlShape
import id.rpgtl.app.ui.theme.statusEdgeColor
import uniffi.rpgtl_core.FfiEntryDetail
import uniffi.rpgtl_core.FfiNeighborDirection
import uniffi.rpgtl_core.FfiSameOriginalCount

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun FocusReviewScreen(
    entryId: Long,
    vm: ReviewViewModel,
    onNavigateEntry: (Long) -> Unit,
    onBack: () -> Unit,
) {
    val state by vm.focusState.collectAsStateWithLifecycle()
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
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OutlinedButton(
                onClick = { vm.flushDirtyAndBack(onBack) },
                shape = ControlShape,
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp),
                modifier = Modifier.heightIn(min = 40.dp),
            ) {
                Text("Kembali", maxLines = 1, softWrap = false)
            }
            Text(
                "Fokus Review #$entryId",
                style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
            )
            Spacer(modifier = Modifier.height(1.dp))
        }

        if (state.busy) {
            LinearProgressIndicator(
                modifier = Modifier.fillMaxWidth(),
                trackColor = MaterialTheme.colorScheme.surfaceVariant,
            )
        }
        state.error?.let { NoticeBanner(it, isError = true) }
        state.message?.let { NoticeBanner(it, isError = false) }

        val detail = state.detail ?: return@Column

        OriginalMetaCard(detail = detail, onCutRiskTap = { cutRiskTip = it })

        FocusDraftField(
            draft = state.draft,
            onDraftChange = vm::updateFocusDraft,
        )

        // Flags (full row clickable)
        SectionCard(
            contentPadding = PaddingValues(horizontal = 8.dp, vertical = 4.dp),
            verticalArrangement = Arrangement.spacedBy(0.dp),
        ) {
            FlagCheckRow("Sudah dicek", state.reviewed, vm::setFocusReviewed)
            HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
            FlagCheckRow("Cek nanti", state.checkLater, vm::setFocusCheckLater)
            HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
            FlagCheckRow("Jangan diterjemahkan (lewati)", state.skipped, vm::setFocusSkipped)
        }

        SameOriginalAction(
            sameCount = state.sameCount,
            onConfirm = vm::applyToSameOriginal,
        )

        // Save + Retranslate
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(
                onClick = { vm.saveFocusEdit() },
                enabled = !state.busy,
                shape = ControlShape,
                contentPadding = CompactButtonPadding,
                modifier = Modifier.weight(1f).heightIn(min = 46.dp),
            ) {
                Text("Simpan", maxLines = 1, softWrap = false)
            }
            OutlinedButton(
                onClick = vm::retranslateFocusEntry,
                enabled = !state.busy,
                shape = ControlShape,
                contentPadding = CompactButtonPadding,
                modifier = Modifier.weight(1f).heightIn(min = 46.dp),
            ) {
                Text("Terjemah ulang", maxLines = 1, softWrap = false)
            }
        }

        // Prev / Next / Next Error
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(
                onClick = { vm.navigateNeighbor(FfiNeighborDirection.PREV, onNavigateEntry) },
                enabled = !state.busy,
                shape = ControlShape,
                contentPadding = CompactButtonPadding,
                modifier = Modifier.weight(1f).heightIn(min = 44.dp),
            ) {
                Text("Sebelumnya", maxLines = 1, softWrap = false)
            }
            OutlinedButton(
                onClick = { vm.navigateNeighbor(FfiNeighborDirection.NEXT, onNavigateEntry) },
                enabled = !state.busy,
                shape = ControlShape,
                contentPadding = CompactButtonPadding,
                modifier = Modifier.weight(1f).heightIn(min = 44.dp),
            ) {
                Text("Berikutnya", maxLines = 1, softWrap = false)
            }
        }
        OutlinedButton(
            onClick = { vm.navigateNeighbor(FfiNeighborDirection.NEXT_ERROR, onNavigateEntry) },
            enabled = !state.busy,
            shape = ControlShape,
            contentPadding = CompactButtonPadding,
            modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
        ) {
            Text("Error berikutnya", maxLines = 1, softWrap = false)
        }

        ContextBeforeCard(
            detail = detail,
            expanded = showContext,
            onToggle = { showContext = !showContext },
        )

        HelpRefsCard(detail = detail, onPickRef = vm::updateFocusDraft)

        Spacer(modifier = Modifier.height(12.dp))
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun OriginalMetaCard(
    detail: FfiEntryDetail,
    onCutRiskTap: (String) -> Unit,
) {
    SectionCard(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                "${detail.category} · ${detail.file}",
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            StatusBadge(text = detail.status, color = statusEdgeColor(detail.status))
        }
        if (detail.speaker.isNotBlank()) {
            Text(
                "Pembicara: ${detail.speaker}",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
            )
        }
        Text("Teks asli", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(detail.original, style = MaterialTheme.typography.bodyLarge)
        if (detail.error.isNotBlank()) {
            Text(detail.error, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
        }
        val hasBadges = detail.longLine || detail.codeDiff || detail.cutRisk != null
        if (hasBadges) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (detail.longLine) StatusBadge(text = "baris panjang", color = MaterialTheme.colorScheme.tertiary)
                if (detail.codeDiff) StatusBadge(text = "kode berubah", color = MaterialTheme.colorScheme.error)
                detail.cutRisk?.let { cr ->
                    Box(
                        modifier = Modifier
                            .clip(BadgeShape)
                            .clickable { onCutRiskTap(cr) },
                    ) {
                        StatusBadge(text = "Mungkin terpotong", color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
    }
}

@Composable
private fun FocusDraftField(
    draft: String,
    onDraftChange: (String) -> Unit,
) {
    OutlinedTextField(
        value = draft,
        onValueChange = onDraftChange,
        label = { Text("Terjemahan") },
        shape = ControlShape,
        modifier = Modifier.fillMaxWidth(),
        minLines = 4,
        maxLines = 10,
    )
}

@Composable
private fun SameOriginalAction(
    sameCount: FfiSameOriginalCount?,
    onConfirm: () -> Unit,
) {
    sameCount?.let { same ->
        if (same.count > 0uL) {
            val warn = if (same.editedCount > 0uL) " (${formatCount(same.editedCount)} manual)" else ""
            TwoTapConfirmButton(
                label = "Terapkan ke ${formatCount(same.count)} teks sama$warn",
                confirmLabel = "Yakin terapkan (${formatCount(same.count)})?",
                outlined = true,
                onConfirm = onConfirm,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }
}

@Composable
private fun ContextBeforeCard(
    detail: FfiEntryDetail,
    expanded: Boolean,
    onToggle: () -> Unit,
) {
    if (detail.contextBefore.isEmpty()) return
    SectionCard(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        TextButton(onClick = onToggle, shape = ControlShape) {
            Text(
                if (expanded) "Sembunyikan konteks (${detail.contextBefore.size})"
                else "Tampilkan konteks (${detail.contextBefore.size})",
            )
        }
        if (expanded) {
            detail.contextBefore.forEachIndexed { idx, ctx ->
                if (idx > 0) {
                    HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
                }
                Text(ctx.original, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (ctx.translation.isNotBlank()) {
                    Text(ctx.translation, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
private fun HelpRefsCard(
    detail: FfiEntryDetail,
    onPickRef: (String) -> Unit,
) {
    if (detail.glossaryHits.isEmpty() && detail.similarRefs.isEmpty()) return
    SectionCard(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Bantuan", style = MaterialTheme.typography.titleSmall.copy(fontWeight = FontWeight.SemiBold))
        if (detail.glossaryHits.isNotEmpty()) {
            Text("Glosarium cocok", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            detail.glossaryHits.forEach { g ->
                Text("• ${g.src} = ${g.dst}", style = MaterialTheme.typography.bodySmall)
            }
        }
        if (detail.similarRefs.isNotEmpty()) {
            Text("Terjemahan serupa", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            detail.similarRefs.forEachIndexed { idx, sim ->
                if (idx > 0) {
                    HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline.copy(alpha = 0.5f))
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(sim.original, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        Text(sim.translation, style = MaterialTheme.typography.bodySmall)
                    }
                    TextButton(onClick = { onPickRef(sim.translation) }, shape = ControlShape) {
                        Text("Pakai", maxLines = 1, softWrap = false)
                    }
                }
            }
        }
    }
}

@Composable
private fun FlagCheckRow(
    label: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 44.dp)
            .clickable { onCheckedChange(!checked) }
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked = checked, onCheckedChange = onCheckedChange)
        Text(label, style = MaterialTheme.typography.bodyMedium)
    }
}
