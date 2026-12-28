package id.rpgtl.app.ui.pengaturan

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
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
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
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.viewmodel.compose.viewModel
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.ui.common.TwoTapConfirmButton
import java.util.Locale

@Composable
fun PengaturanScreen(
    vm: PengaturanViewModel = viewModel(),
) {
    val state by vm.state.collectAsState()
    val app = LocalContext.current.applicationContext as RpgtlApp
    val keyWarning by app.keyWarningFlow.collectAsState()
    val activePid by app.activeProjectIdFlow.collectAsState()
    var showKey by remember { mutableStateOf(false) }

    LaunchedEffect(activePid) {
        vm.refresh()
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text("Pengaturan", style = MaterialTheme.typography.headlineSmall)

        keyWarning?.let { w ->
            Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer)) {
                Text(w, modifier = Modifier.padding(12.dp), color = MaterialTheme.colorScheme.onErrorContainer)
            }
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

        // ===== GLOBAL SECTION =====
        state.globalCfg?.let { g ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text("Pengaturan Global (Provider & Mesin)", style = MaterialTheme.typography.titleMedium)

                    OutlinedTextField(
                        value = g.baseUrl,
                        onValueChange = { v -> vm.updateGlobal { it.copy(baseUrl = v) } },
                        label = { Text("Base URL (HTTPS / localhost)") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    OutlinedTextField(
                        value = state.apiKey,
                        onValueChange = vm::setApiKey,
                        label = { Text("API Key") },
                        singleLine = true,
                        visualTransformation = if (showKey) VisualTransformation.None else PasswordVisualTransformation(),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Checkbox(checked = state.rememberKey, onCheckedChange = vm::setRememberKey)
                        Text("Ingat key di perangkat ini (Keystore)", modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        Checkbox(checked = showKey, onCheckedChange = { showKey = it })
                        Text("Tampil", style = MaterialTheme.typography.bodySmall)
                    }
                    OutlinedTextField(
                        value = g.model,
                        onValueChange = { v -> vm.updateGlobal { it.copy(model = v) } },
                        label = { Text("Model") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )

                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text("Mode cepat OpenRouter (matikan reasoning)", modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        Switch(checked = g.fast, onCheckedChange = { v -> vm.updateGlobal { it.copy(fast = v) } })
                    }

                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text("Auto-tune batch & konkurensi", modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        Switch(checked = g.auto, onCheckedChange = { v -> vm.updateGlobal { it.copy(auto = v) } })
                    }

                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = g.temperature.toString(),
                            onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateGlobal { it.copy(temperature = n) } } },
                            label = { Text("Temp") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = g.timeout.toString(),
                            onValueChange = { v -> v.toULongOrNull()?.let { n -> vm.updateGlobal { it.copy(timeout = n) } } },
                            label = { Text("Timeout (d)") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = g.maxTokens.toString(),
                            onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(maxTokens = n) } } },
                            label = { Text("MaxTok") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }

                    if (!g.auto) {
                        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                value = g.batchSize.toString(),
                                onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(batchSize = n) } } },
                                label = { Text("Batch") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedTextField(
                                value = g.maxChars.toString(),
                                onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(maxChars = n) } } },
                                label = { Text("MaxChar") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedTextField(
                                value = g.concurrency.toString(),
                                onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(concurrency = n) } } },
                                label = { Text("Par") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedTextField(
                                value = g.delay.toString(),
                                onValueChange = { v -> v.toULongOrNull()?.let { n -> vm.updateGlobal { it.copy(delay = n) } } },
                                label = { Text("Delay ms") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                        }
                    }

                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = g.priceIn.toString(),
                            onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateGlobal { it.copy(priceIn = n) } } },
                            label = { Text("Harga in /1M") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = g.priceOut.toString(),
                            onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateGlobal { it.copy(priceOut = n) } } },
                            label = { Text("Harga out /1M") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }

                    Text("Putaran perbaikan otomatis (fixRounds):", style = MaterialTheme.typography.labelMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf(0u, 1u, 2u).forEach { r ->
                            FilterChip(
                                selected = g.fixRounds == r,
                                onClick = { vm.updateGlobal { it.copy(fixRounds = r) } },
                                label = { Text("$r") },
                            )
                        }
                    }

                    OutlinedTextField(
                        value = g.extraBody,
                        onValueChange = { v -> vm.updateGlobal { it.copy(extraBody = v) } },
                        label = { Text("Extra body JSON (opsional)") },
                        modifier = Modifier.fillMaxWidth(),
                        minLines = 2,
                    )

                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = vm::saveGlobal, modifier = Modifier.weight(1f)) {
                            Text("Simpan Global")
                        }
                        OutlinedButton(
                            onClick = vm::testConnection,
                            enabled = !state.testing,
                            modifier = Modifier.weight(1f),
                        ) {
                            Text(if (state.testing) "Menguji..." else "Tes koneksi")
                        }
                    }
                    state.testResult?.let { tr ->
                        Text(tr, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }

        // ===== ACTIVE PROJECT SECTION =====
        val proj = state.activeProject
        val pcfg = state.projectCfg
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    if (proj != null) "Proyek Aktif: ${proj.id} (${proj.engine})" else "Proyek Aktif (belum dipilih)",
                    style = MaterialTheme.typography.titleMedium,
                )
                if (proj == null || pcfg == null) {
                    Text(
                        "Pilih proyek di tab Proyek untuk mengatur glosarium, gaya, catatan karakter, dan lebar baris khusus proyek tersebut.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    OutlinedTextField(
                        value = pcfg.style,
                        onValueChange = { v -> vm.updateProjectCfg { it.copy(style = v) } },
                        label = { Text("Gaya terjemahan") },
                        modifier = Modifier.fillMaxWidth(),
                        minLines = 3,
                    )
                    OutlinedTextField(
                        value = pcfg.glossary,
                        onValueChange = { v -> vm.updateProjectCfg { it.copy(glossary = v) } },
                        label = { Text("Glosarium (satu per baris: sumber = tujuan)") },
                        modifier = Modifier.fillMaxWidth(),
                        minLines = 3,
                    )
                    OutlinedTextField(
                        value = pcfg.charNotes,
                        onValueChange = { v -> vm.updateProjectCfg { it.copy(charNotes = v) } },
                        label = { Text("Catatan karakter (nama = gaya bicara)") },
                        modifier = Modifier.fillMaxWidth(),
                        minLines = 2,
                    )
                    OutlinedTextField(
                        value = pcfg.pluginAllow,
                        onValueChange = { v -> vm.updateProjectCfg { it.copy(pluginAllow = v) } },
                        label = { Text("pluginAllow") },
                        modifier = Modifier.fillMaxWidth(),
                        minLines = 2,
                    )
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = pcfg.wrapWidth.toString(),
                            onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapWidth = n) } } },
                            label = { Text("Wrap lebar") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = pcfg.wrapFace.toString(),
                            onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapFace = n) } } },
                            label = { Text("Wajah") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = pcfg.wrapRows.toString(),
                            onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapRows = n) } } },
                            label = { Text("Baris") },
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text("Hitung lebar piksel (perkiraan font sistem Android)", modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        Switch(checked = pcfg.wrapPx, onCheckedChange = { v -> vm.updateProjectCfg { it.copy(wrapPx = v) } })
                    }
                    if (pcfg.wrapPx) {
                        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                value = pcfg.wrapFont,
                                onValueChange = { v -> vm.updateProjectCfg { it.copy(wrapFont = v) } },
                                label = { Text("Font") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedTextField(
                                value = pcfg.wrapFontSize.toString(),
                                onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapFontSize = n) } } },
                                label = { Text("Ukuran") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                        }
                        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                value = pcfg.wrapBox.toString(),
                                onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapBox = n) } } },
                                label = { Text("Lebar kotak px") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedTextField(
                                value = pcfg.wrapBoxFace.toString(),
                                onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapBoxFace = n) } } },
                                label = { Text("Dengan wajah px") },
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                        }
                    }
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text("Batas panjang label otomatis", modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                        Switch(checked = pcfg.labelMax, onCheckedChange = { v -> vm.updateProjectCfg { it.copy(labelMax = v) } })
                    }
                    Text("Mode plugin Message Core:", style = MaterialTheme.typography.labelMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf("tag" to "Beri <WordWrap>", "off" to "Matikan wrap").forEach { (code, label) ->
                            FilterChip(
                                selected = pcfg.msgWrap == code,
                                onClick = { vm.updateProjectCfg { it.copy(msgWrap = code) } },
                                label = { Text(label) },
                            )
                        }
                    }
                    Button(onClick = vm::saveProject, modifier = Modifier.fillMaxWidth()) {
                        Text("Simpan Pengaturan Proyek ${proj.id}")
                    }
                }
            }
        }

        // ===== STORAGE SECTION =====
        state.storageStats?.let { st ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Penyimpanan Lokal", style = MaterialTheme.typography.titleMedium)
                    val dbMb = String.format(Locale.US, "%.2f", st.dbBytes.toDouble() / (1024.0 * 1024.0))
                    val cacheKb = String.format(Locale.US, "%.1f", st.cacheBytes.toDouble() / 1024.0)
                    Text("Database SQLite: $dbMb MB · ${st.projectCount} proyek · ${st.entryCount} entri")
                    Text("Cache terjemahan: ${st.cacheCount} item ($cacheKb KB)")
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        TwoTapConfirmButton(
                            label = "Kosongkan cache",
                            confirmLabel = "Yakin?",
                            outlined = true,
                            onConfirm = vm::clearCache,
                            modifier = Modifier.weight(1f),
                        )
                        TwoTapConfirmButton(
                            label = "Hapus semua",
                            confirmLabel = "Yakin hapus?",
                            outlined = true,
                            destructive = true,
                            onConfirm = vm::resetAllData,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(12.dp))
    }
}
