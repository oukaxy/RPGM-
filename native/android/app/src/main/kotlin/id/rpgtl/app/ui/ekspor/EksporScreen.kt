package id.rpgtl.app.ui.ekspor

import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import id.rpgtl.app.RpgtlApp

@Composable
fun EksporScreen(
    vm: EksporViewModel = viewModel(),
) {
    val state by vm.state.collectAsState()
    val context = LocalContext.current
    val app = context.applicationContext as RpgtlApp
    val activePid by app.activeProjectIdFlow.collectAsState()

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
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Ekspor", style = MaterialTheme.typography.headlineSmall)

        val proj = state.project
        if (proj == null) {
            Card(modifier = Modifier.fillMaxWidth()) {
                Text("Pilih proyek terlebih dahulu di tab Proyek.", modifier = Modifier.padding(16.dp))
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

        if (state.busy) {
            LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
        }

        // Patch ZIP card
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Patch ZIP (${proj.engine})", style = MaterialTheme.typography.titleMedium)
                Button(
                    onClick = vm::buildPatchZip,
                    enabled = !state.busy,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("Buat patch (.zip)")
                }
                state.patchFile?.let { file ->
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            onClick = { savePatchLauncher.launch("patch-${proj.id}.zip") },
                            modifier = Modifier.weight(1f),
                        ) {
                            Text("Simpan ke perangkat")
                        }
                        OutlinedButton(
                            onClick = {
                                val intent = vm.createShareIntent(file, "application/zip")
                                context.startActivity(Intent.createChooser(intent, "Bagikan patch ZIP"))
                            },
                            modifier = Modifier.weight(1f),
                        ) {
                            Text("Bagikan")
                        }
                    }
                }
                state.patchResult?.let { res ->
                    if (res.problems.isNotEmpty()) {
                        Text("Masalah (diff guard):", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.error)
                        res.problems.take(20).forEach { p ->
                            Text("• $p", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                        }
                    }
                    if (res.empty) {
                        Text("Tidak ada teks selesai yang siap diterapkan ke patch.")
                    }
                    Text("patch-report.txt", style = MaterialTheme.typography.labelMedium)
                    Text(
                        res.report,
                        style = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }

        // VX Ace RGSS3A rebuild card
        if (proj.engine == "VX Ace") {
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("Bangun ulang Game.rgss3a", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "Pilih arsip Game.rgss3a asli. Sistem mengalirkan ulang seluruh aset non-data tanpa memuat arsip ke RAM.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Button(
                        onClick = { pickOrigRgssLauncher.launch(arrayOf("*/*")) },
                        enabled = !state.busy,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("Pilih Game.rgss3a asli & rebuild")
                    }
                    state.rgssFile?.let {
                        Button(
                            onClick = { saveRgssLauncher.launch("Game.rgss3a") },
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Text("Simpan Game.rgss3a baru")
                        }
                    }
                    state.rgssResult?.let { res ->
                        if (res.problems.isNotEmpty()) {
                            res.problems.take(20).forEach { p ->
                                Text("• $p", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                            }
                        } else {
                            Text("File .rvdata2 diganti: ${res.replaced}")
                        }
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(12.dp))
    }
}
