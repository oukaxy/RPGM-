package id.rpgtl.app.ui.pengaturan

import androidx.compose.foundation.clickable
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
import androidx.compose.material3.Checkbox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import id.rpgtl.app.R
import id.rpgtl.app.RpgtlApp
import id.rpgtl.app.ui.common.CompactButtonPadding
import id.rpgtl.app.ui.common.KeyValueRow
import id.rpgtl.app.ui.common.NoticeBanner
import id.rpgtl.app.ui.common.SectionCard
import id.rpgtl.app.ui.common.StatusBadge
import id.rpgtl.app.ui.common.TwoTapConfirmButton
import id.rpgtl.app.ui.common.formatCount
import id.rpgtl.app.ui.theme.ControlShape
import java.util.Locale

private val FIX_ROUND_OPTIONS = listOf(0u, 1u, 2u)
private val MSG_WRAP_OPTIONS = listOf("tag" to "Beri <WordWrap>", "off" to "Matikan wrap")

@Composable
fun PengaturanScreen(
    vm: PengaturanViewModel = viewModel(),
) {
    val state by vm.state.collectAsStateWithLifecycle()
    val app = LocalContext.current.applicationContext as RpgtlApp
    val keyWarning by app.keyWarningFlow.collectAsStateWithLifecycle()
    val activePid by app.activeProjectIdFlow.collectAsStateWithLifecycle()
    var showKey by remember { mutableStateOf(false) }

    LaunchedEffect(activePid) {
        vm.refresh()
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Text(
            text = "Setelan",
            style = MaterialTheme.typography.headlineSmall.copy(fontWeight = FontWeight.SemiBold),
        )

        keyWarning?.let { NoticeBanner(it, isError = true) }
        state.error?.let { NoticeBanner(it, isError = true) }
        state.message?.let { NoticeBanner(it, isError = false) }

        // ===== GLOBAL SECTION =====
        state.globalCfg?.let { g ->
            SectionCard {
                Text(
                    "Provider & Mesin (Global)",
                    style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
                )

                OutlinedTextField(
                    value = g.baseUrl,
                    onValueChange = { v -> vm.updateGlobal { it.copy(baseUrl = v) } },
                    label = { Text("Base URL (HTTPS / localhost)") },
                    shape = ControlShape,
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = state.apiKey,
                    onValueChange = vm::setApiKey,
                    label = { Text("API Key") },
                    shape = ControlShape,
                    singleLine = true,
                    visualTransformation = if (showKey) VisualTransformation.None else PasswordVisualTransformation(),
                    trailingIcon = {
                        IconButton(onClick = { showKey = !showKey }) {
                            Icon(
                                painter = painterResource(
                                    if (showKey) R.drawable.ic_visibility_off else R.drawable.ic_visibility,
                                ),
                                contentDescription = if (showKey) "Sembunyikan API Key" else "Tampilkan API Key",
                            )
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 44.dp)
                        .clickable { vm.setRememberKey(!state.rememberKey) },
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(checked = state.rememberKey, onCheckedChange = vm::setRememberKey)
                    Text(
                        "Ingat key di perangkat ini (Keystore)",
                        style = MaterialTheme.typography.bodySmall,
                        modifier = Modifier.weight(1f),
                    )
                }
                OutlinedTextField(
                    value = g.model,
                    onValueChange = { v -> vm.updateGlobal { it.copy(model = v) } },
                    label = { Text("Model") },
                    shape = ControlShape,
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )

                HorizontalDivider(thickness = 1.dp, color = MaterialTheme.colorScheme.outline.copy(alpha = 0.6f))

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 44.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Mode cepat OpenRouter (matikan reasoning)",
                        modifier = Modifier.weight(1f).padding(end = 8.dp),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Switch(checked = g.fast, onCheckedChange = { v -> vm.updateGlobal { it.copy(fast = v) } })
                }

                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 44.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Auto-tune batch & konkurensi",
                        modifier = Modifier.weight(1f).padding(end = 8.dp),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Switch(checked = g.auto, onCheckedChange = { v -> vm.updateGlobal { it.copy(auto = v) } })
                }

                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = g.temperature.toString(),
                        onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateGlobal { it.copy(temperature = n) } } },
                        label = { Text("Temp", maxLines = 1) },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = g.timeout.toString(),
                        onValueChange = { v -> v.toULongOrNull()?.let { n -> vm.updateGlobal { it.copy(timeout = n) } } },
                        label = { Text("Timeout", maxLines = 1) },
                        suffix = { Text("d") },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = g.maxTokens.toString(),
                        onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(maxTokens = n) } } },
                        label = { Text("MaxTok", maxLines = 1) },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }

                if (!g.auto) {
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = g.batchSize.toString(),
                            onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(batchSize = n) } } },
                            label = { Text("Batch", maxLines = 1) },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = g.maxChars.toString(),
                            onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(maxChars = n) } } },
                            label = { Text("MaxChar", maxLines = 1) },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = g.concurrency.toString(),
                            onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateGlobal { it.copy(concurrency = n) } } },
                            label = { Text("Paralel", maxLines = 1) },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = g.delay.toString(),
                            onValueChange = { v -> v.toULongOrNull()?.let { n -> vm.updateGlobal { it.copy(delay = n) } } },
                            label = { Text("Delay", maxLines = 1) },
                            suffix = { Text("ms") },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }

                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = g.priceIn.toString(),
                        onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateGlobal { it.copy(priceIn = n) } } },
                        label = { Text("Harga in /1M", maxLines = 1) },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = g.priceOut.toString(),
                        onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateGlobal { it.copy(priceOut = n) } } },
                        label = { Text("Harga out /1M", maxLines = 1) },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }

                Text(
                    "Putaran perbaikan otomatis",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FIX_ROUND_OPTIONS.forEach { r ->
                        FilterChip(
                            selected = g.fixRounds == r,
                            onClick = { vm.updateGlobal { it.copy(fixRounds = r) } },
                            shape = ControlShape,
                            label = { Text("$r", maxLines = 1, softWrap = false) },
                        )
                    }
                }

                OutlinedTextField(
                    value = g.extraBody,
                    onValueChange = { v -> vm.updateGlobal { it.copy(extraBody = v) } },
                    label = { Text("Extra body JSON (opsional)") },
                    shape = ControlShape,
                    modifier = Modifier.fillMaxWidth(),
                    minLines = 2,
                )

                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        onClick = vm::saveGlobal,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text("Simpan Global", maxLines = 1, softWrap = false, overflow = TextOverflow.Ellipsis)
                    }
                    OutlinedButton(
                        onClick = vm::testConnection,
                        enabled = !state.testing,
                        shape = ControlShape,
                        contentPadding = CompactButtonPadding,
                        modifier = Modifier.weight(1f).heightIn(min = 44.dp),
                    ) {
                        Text(
                            if (state.testing) "Menguji..." else "Tes koneksi",
                            maxLines = 1,
                            softWrap = false,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                state.testResult?.let { tr ->
                    Text(
                        tr,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (tr.startsWith("OK")) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
                    )
                }
            }
        }

        // ===== ACTIVE PROJECT SECTION =====
        val proj = state.activeProject
        val pcfg = state.projectCfg
        SectionCard {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    "Proyek Aktif",
                    style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
                )
                if (proj != null) {
                    StatusBadge(text = "${proj.id} · ${proj.engine}", color = MaterialTheme.colorScheme.primary)
                }
            }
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
                    shape = ControlShape,
                    modifier = Modifier.fillMaxWidth(),
                    minLines = 3,
                )
                OutlinedTextField(
                    value = pcfg.glossary,
                    onValueChange = { v -> vm.updateProjectCfg { it.copy(glossary = v) } },
                    label = { Text("Glosarium (sumber = tujuan)") },
                    shape = ControlShape,
                    modifier = Modifier.fillMaxWidth(),
                    minLines = 3,
                )
                OutlinedTextField(
                    value = pcfg.charNotes,
                    onValueChange = { v -> vm.updateProjectCfg { it.copy(charNotes = v) } },
                    label = { Text("Catatan karakter (nama = gaya)") },
                    shape = ControlShape,
                    modifier = Modifier.fillMaxWidth(),
                    minLines = 2,
                )
                OutlinedTextField(
                    value = pcfg.pluginAllow,
                    onValueChange = { v -> vm.updateProjectCfg { it.copy(pluginAllow = v) } },
                    label = { Text("pluginAllow") },
                    shape = ControlShape,
                    modifier = Modifier.fillMaxWidth(),
                    minLines = 2,
                )
                Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = pcfg.wrapWidth.toString(),
                        onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapWidth = n) } } },
                        label = { Text("Lebar", maxLines = 1) },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = pcfg.wrapFace.toString(),
                        onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapFace = n) } } },
                        label = { Text("Wajah", maxLines = 1) },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    OutlinedTextField(
                        value = pcfg.wrapRows.toString(),
                        onValueChange = { v -> v.toUIntOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapRows = n) } } },
                        label = { Text("Baris", maxLines = 1) },
                        shape = ControlShape,
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Hitung lebar piksel (font sistem Android)",
                        modifier = Modifier.weight(1f).padding(end = 8.dp),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Switch(checked = pcfg.wrapPx, onCheckedChange = { v -> vm.updateProjectCfg { it.copy(wrapPx = v) } })
                }
                if (pcfg.wrapPx) {
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = pcfg.wrapFont,
                            onValueChange = { v -> vm.updateProjectCfg { it.copy(wrapFont = v) } },
                            label = { Text("Font", maxLines = 1) },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = pcfg.wrapFontSize.toString(),
                            onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapFontSize = n) } } },
                            label = { Text("Ukuran", maxLines = 1) },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            value = pcfg.wrapBox.toString(),
                            onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapBox = n) } } },
                            label = { Text("Kotak px", maxLines = 1) },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                        OutlinedTextField(
                            value = pcfg.wrapBoxFace.toString(),
                            onValueChange = { v -> v.toDoubleOrNull()?.let { n -> vm.updateProjectCfg { it.copy(wrapBoxFace = n) } } },
                            label = { Text("Wajah px", maxLines = 1) },
                            shape = ControlShape,
                            singleLine = true,
                            modifier = Modifier.weight(1f),
                        )
                    }
                }
                Row(
                    modifier = Modifier.fillMaxWidth().heightIn(min = 44.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        "Batas panjang label otomatis",
                        modifier = Modifier.weight(1f).padding(end = 8.dp),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Switch(checked = pcfg.labelMax, onCheckedChange = { v -> vm.updateProjectCfg { it.copy(labelMax = v) } })
                }
                Text(
                    "Mode plugin Message Core",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    MSG_WRAP_OPTIONS.forEach { (code, label) ->
                        FilterChip(
                            selected = pcfg.msgWrap == code,
                            onClick = { vm.updateProjectCfg { it.copy(msgWrap = code) } },
                            shape = ControlShape,
                            label = { Text(label, maxLines = 1, softWrap = false) },
                        )
                    }
                }
                Button(
                    onClick = vm::saveProject,
                    shape = ControlShape,
                    contentPadding = CompactButtonPadding,
                    modifier = Modifier.fillMaxWidth().heightIn(min = 46.dp),
                ) {
                    Text("Simpan Proyek", maxLines = 1, softWrap = false)
                }
            }
        }

        // ===== STORAGE SECTION =====
        state.storageStats?.let { st ->
            SectionCard(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Penyimpanan Lokal",
                    style = MaterialTheme.typography.titleMedium.copy(fontWeight = FontWeight.SemiBold),
                )
                val dbMb = String.format(Locale.US, "%.2f MB", st.dbBytes.toDouble() / (1024.0 * 1024.0))
                val cacheKb = String.format(Locale.US, "%.1f KB", st.cacheBytes.toDouble() / 1024.0)
                KeyValueRow(label = "Database SQLite", value = dbMb)
                KeyValueRow(label = "Proyek / entri", value = "${formatCount(st.projectCount)} / ${formatCount(st.entryCount)}")
                KeyValueRow(label = "Cache terjemahan", value = "${formatCount(st.cacheCount)} ($cacheKb)")
                Row(
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    TwoTapConfirmButton(
                        label = "Hapus cache",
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

        Spacer(modifier = Modifier.height(8.dp))
    }
}
