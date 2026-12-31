package id.rpgtl.app.ui.ekspor

import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.ui.common.CompactButtonPadding
import id.rpgtl.app.ui.common.NoticeBanner
import id.rpgtl.app.ui.common.SectionCard
import id.rpgtl.app.ui.common.StatusBadge
import id.rpgtl.app.ui.common.formatCount
import id.rpgtl.app.ui.theme.ControlShape

@Composable
fun EksporScreen(
    vm: EksporViewModel = viewModel(),
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val app = context.applicationContext as RpgtlApp
    val activePid by app.activeProjectIdFlow.collectAsStateWithLifecycle()

    LaunchedEffect(activePid) {
        vm.refresh()
    }

    val savePatchLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        uri?.let(vm::savePatchToUri)
    }
    val pickOrigRgssLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let(vm::rebuildRgss3a)
    }
    val saveRgssLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
        uri?.let(vm::saveRgssToUri)
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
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
                text = "Ekspor",
                style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.SemiBold),
            )
            state.project?.let { p ->
                StatusBadge(text = "${p.id} · ${p.engine}", color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }

        val proj = state.project
        if (proj == null) {
            SectionCard {
                Text(
                    "Pilih proyek terlebih dahulu di tab Proyek.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            return@Column
        }

        state.error?.let { NoticeBanner(it, isError = true) }
        state.message?.let { NoticeBanner(it, isError = false) }

        if (state.busy) {
            LinearProgressIndicator(
                modifier = Modifier.fillMaxWidth(),
                trackColor = MaterialTheme.colorScheme.surfaceVariant,
            )
        }

        // Patch ZIP card
        SectionCard {
            Text("Patch ZIP", style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
            Text(
                "Hasilkan file data yang sudah diterjemahkan (lolos diff guard) beserta patch-report.txt.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Button(
                onClick = vm::buildPatchZip,
                enabled = !state.busy,
                shape = ControlShape,
                contentPadding = CompactButtonPadding,
                modifier = Modifier.fillMaxWidth().heightIn(min = 46.dp),
            ) {
                Text("Buat patch (.zip)", maxLines = 1, softWrap = false)
            }
            state.patchFile?.let { file ->
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = { savePatchLauncher.launch("patch-${proj.id}.zip") },
                        enabled = !state.busy,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text("Simpan", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                    }
                    OutlinedButton(
                        onClick = {
                            val intent = vm.createShareIntent(file, "application/zip")
                            context.startActivity(Intent.createChooser(intent, "Bagikan patch ZIP"))
                        },
                        enabled = !state.busy,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text("Bagikan", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            state.patchResult?.let { res ->
                if (res.problems.isNotEmpty()) {
                    Text(
                        "Masalah (diff guard):",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.error,
                    )
                    res.problems.take(20).forEach { p ->
                        Text("• $p", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                    }
                }
                if (res.empty) {
                    Text(
                        "Tidak ada teks selesai yang siap diterapkan ke patch.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Text("patch-report.txt", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Surface(
                    shape = ControlShape,
                    color = MaterialTheme.colorScheme.surfaceVariant,
                    border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        res.report,
                        modifier = Modifier.padding(12.dp),
                        style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                        color = MaterialTheme.colorScheme.onSurface,
                    )
                }
            }
        }

        // VX Ace RGSS3A rebuild card
        if (proj.engine == "VX Ace") {
            SectionCard {
                Text("Bangun ulang Game.rgss3a", style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold))
                Text(
                    "Pilih arsip Game.rgss3a asli. Sistem mengalirkan ulang seluruh aset non-data secara streaming tanpa memuat arsip ke RAM.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Button(
                    onClick = { pickOrigRgssLauncher.launch(arrayOf("*/*")) },
                    enabled = !state.busy,
                    shape = ControlShape,
                    contentPadding = CompactButtonPadding,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 46.dp),
                ) {
                    Text("Pilih Game.rgss3a asli & rebuild", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                }
                state.rgssFile?.let {
                    Button(
                        onClick = { saveRgssLauncher.launch("Game.rgss3a") },
                        enabled = !state.busy,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                    ) {
                        Text("Simpan Game.rgss3a baru", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                    }
                }
                state.rgssResult?.let { res ->
                    if (res.problems.isNotEmpty()) {
                        res.problems.take(20).forEach { p ->
                            Text("• $p", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                        }
                    } else {
                        Text(
                            "File .rvdata2 diganti: ${formatCount(res.replaced)}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(8.dp))
    }
}
