package com.conipainter.app.ui

import android.graphics.BitmapFactory
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Brush
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.FileDownload
import androidx.compose.material.icons.rounded.FileUpload
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import com.conipainter.app.engine.GalleryExport
import com.conipainter.app.engine.ProjectEntry
import com.conipainter.app.engine.ProjectStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.roundToInt

private data class CanvasPreset(val label: String, val width: Int, val height: Int, val dpi: Int)

/**
 * v0.2 gallery home (FR-201 / FR-202). Default entry screen: 2-column grid on
 * phones, 4-column on tablets. Thumbnails and metadata are read straight from
 * each project's header + embedded 256px JPEG so listing never decompresses a
 * canvas.
 */
@Composable
fun GalleryScreen(
    version: Int,
    compact: Boolean,
    onOpenProject: (String) -> Unit,
    onCreateProject: (width: Int, height: Int, dpi: Int, bgColor: Int, name: String, onResult: (String?) -> Unit) -> Unit,
    onNotify: (String) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var items by remember { mutableStateOf<List<ProjectEntry>>(emptyList()) }
    var loading by remember { mutableStateOf(true) }
    var reloadTick by remember { mutableIntStateOf(0) }
    var newDialogOpen by remember { mutableStateOf(false) }
    var creating by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<ProjectEntry?>(null) }
    var deleteTarget by remember { mutableStateOf<ProjectEntry?>(null) }
    var exportingPath by remember { mutableStateOf<String?>(null) }
    var importing by remember { mutableStateOf(false) }

    fun reload() {
        reloadTick++
    }

    val importPsdLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument()
    ) { uri ->
        if (uri != null && !importing) {
            importing = true
            scope.launch {
                val importedPath = withContext(Dispatchers.IO) {
                    val tmp = File(context.cacheDir, "coni_import_${System.currentTimeMillis()}.psd")
                    try {
                        val copied = runCatching {
                            context.contentResolver.openInputStream(uri)?.use { input ->
                                tmp.outputStream().use { output -> input.copyTo(output) }
                                true
                            } ?: false
                        }.getOrDefault(false)
                        if (!copied) {
                            null
                        } else {
                            val rawName = queryDisplayName(context, uri) ?: "导入的 PSD"
                            val name = rawName.substringBeforeLast('.').ifBlank { "导入的 PSD" }.take(48)
                            ProjectStore.importPsd(context, tmp.absolutePath, name)
                        }
                    } finally {
                        tmp.delete()
                    }
                }
                importing = false
                if (importedPath != null) {
                    reload()
                    onNotify("已导入 PSD")
                    onOpenProject(importedPath)
                } else {
                    onNotify("导入 PSD 失败：文件无效或格式暂不支持")
                }
            }
        }
    }

    LaunchedEffect(version, reloadTick) {
        loading = items.isEmpty()
        val loaded = withContext(Dispatchers.IO) { ProjectStore.list(context) }
        items = loaded
        loading = false
    }

    Surface(
        modifier = Modifier.fillMaxSize(),
        color = CpColors.CanvasBackdrop
    ) {
        Column(Modifier.fillMaxSize().statusBarsPadding().navigationBarsPadding()) {
            // ------------------------------------------------ top bar
            Row(
                Modifier
                    .fillMaxWidth()
                    .height(56.dp)
                    .padding(start = 16.dp, end = 12.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    if (compact) "ConiPainter" else "ConiPainter · 作品画廊",
                    color = CpColors.TextPrimary,
                    fontSize = if (compact) 18.sp else 20.sp,
                    fontWeight = FontWeight.Bold,
                    letterSpacing = 0.2.sp,
                    maxLines = 1
                )
                Spacer(Modifier.weight(1f))
                Row(
                    Modifier
                        .clip(RoundedCornerShape(10.dp))
                        .background(Color(0x16FFFFFF))
                        .border(1.dp, CpColors.Stroke, RoundedCornerShape(10.dp))
                        .clickable(enabled = !importing) {
                            importPsdLauncher.launch(
                                arrayOf(
                                    "image/vnd.adobe.photoshop",
                                    "image/x-photoshop",
                                    "image/*",
                                    "application/octet-stream"
                                )
                            )
                        }
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    if (importing) {
                        CircularProgressIndicator(
                            color = CpColors.Accent,
                            strokeWidth = 2.dp,
                            modifier = Modifier.size(15.dp)
                        )
                    } else {
                        Icon(
                            Icons.Rounded.FileUpload,
                            contentDescription = "导入 PSD",
                            tint = CpColors.TextPrimary,
                            modifier = Modifier.size(17.dp)
                        )
                    }
                    Spacer(Modifier.width(4.dp))
                    Text(
                        if (importing) "导入中" else if (compact) "导入" else "导入 PSD",
                        color = CpColors.TextPrimary,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1
                    )
                }
                Spacer(Modifier.width(8.dp))
                Row(
                    Modifier
                        .clip(RoundedCornerShape(10.dp))
                        .background(CpColors.AccentDim)
                        .border(1.dp, CpColors.Accent.copy(alpha = 0.55f), RoundedCornerShape(10.dp))
                        .clickable { newDialogOpen = true }
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Icon(
                        Icons.Rounded.Add,
                        contentDescription = "新建",
                        tint = CpColors.Accent,
                        modifier = Modifier.size(17.dp)
                    )
                    Spacer(Modifier.width(3.dp))
                    Text(
                        if (compact) "新建" else "新建画布",
                        color = Color(0xFFCCFBF1),
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                }
            }

            Box(Modifier.fillMaxSize()) {
                when {
                    loading && items.isEmpty() -> {
                        CircularProgressIndicator(
                            color = CpColors.Accent,
                            modifier = Modifier.align(Alignment.Center).size(32.dp)
                        )
                    }
                    items.isEmpty() -> {
                        EmptyGallery(
                            onNew = { newDialogOpen = true },
                            modifier = Modifier.align(Alignment.Center)
                        )
                    }
                    else -> {
                        LazyVerticalGrid(
                            columns = GridCells.Fixed(if (compact) 2 else 4),
                            modifier = Modifier.fillMaxSize(),
                            contentPadding = PaddingValues(
                                start = 12.dp, end = 12.dp, top = 4.dp, bottom = 24.dp
                            ),
                            horizontalArrangement = Arrangement.spacedBy(if (compact) 10.dp else 14.dp),
                            verticalArrangement = Arrangement.spacedBy(14.dp)
                        ) {
                            items(items, key = { it.path }) { entry ->
                                ProjectCard(
                                    entry = entry,
                                    compact = compact,
                                    exporting = exportingPath == entry.path,
                                    onOpen = {
                                        if (exportingPath == null) onOpenProject(entry.path)
                                    },
                                    onRename = { renameTarget = entry },
                                    onDuplicate = {
                                        scope.launch {
                                            val copy = withContext(Dispatchers.IO) {
                                                ProjectStore.duplicate(context, entry.path, "${entry.name} 副本")
                                            }
                                            if (copy != null) {
                                                reload()
                                                onNotify("已复制为「${entry.name} 副本」")
                                            } else {
                                                onNotify("复制失败")
                                            }
                                        }
                                    },
                                    onExport = {
                                        if (exportingPath == null) {
                                            exportingPath = entry.path
                                            scope.launch {
                                                val msg = GalleryExport.exportProject(context, entry.path)
                                                exportingPath = null
                                                if (msg != null) onNotify(msg)
                                            }
                                        }
                                    },
                                    onExportPsd = {
                                        if (exportingPath == null) {
                                            exportingPath = entry.path
                                            scope.launch {
                                                val msg = GalleryExport.exportProjectPsd(context, entry.path)
                                                exportingPath = null
                                                if (msg != null) onNotify(msg)
                                            }
                                        }
                                    },
                                    onDelete = { deleteTarget = entry }
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------ new canvas dialog (FR-202)
    if (newDialogOpen) {
        NewCanvasDialog(
            compact = compact,
            busy = creating,
            onDismiss = { if (!creating) newDialogOpen = false },
            onCreate = { w, h, dpi, bg, name ->
                if (!creating) {
                    creating = true
                    onCreateProject(w, h, dpi, bg, name) { path ->
                        creating = false
                        if (path != null) {
                            newDialogOpen = false
                        } else {
                            onNotify("创建工程失败")
                        }
                    }
                }
            }
        )
    }

    // ------------------------------------------------ rename dialog
    renameTarget?.let { target ->
        RenameDialog(
            initial = target.name,
            onDismiss = { renameTarget = null },
            onConfirm = { newName ->
                val ok = ProjectStore.rename(target.path, newName)
                renameTarget = null
                if (ok) reload() else onNotify("重命名失败")
            }
        )
    }

    // ------------------------------------------------ delete confirmation
    deleteTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            containerColor = CpColors.PanelSolid,
            titleContentColor = CpColors.TextPrimary,
            textContentColor = CpColors.TextSecondary,
            title = { Text("删除工程") },
            text = { Text("确定删除「${target.name}」吗？删除后无法恢复。") },
            confirmButton = {
                TextButton(onClick = {
                    val ok = ProjectStore.delete(target.path)
                    deleteTarget = null
                    if (ok) {
                        reload()
                        onNotify("已删除")
                    } else {
                        onNotify("删除失败")
                    }
                }) {
                    Text("删除", color = CpColors.Danger, fontWeight = FontWeight.SemiBold)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) {
                    Text("取消", color = CpColors.TextSecondary)
                }
            }
        )
    }
}

private fun queryDisplayName(context: android.content.Context, uri: Uri): String? {
    var name: String? = null
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) {
            val idx = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (idx >= 0) name = c.getString(idx)
        }
    }
    return name
}

@Composable
private fun EmptyGallery(onNew: () -> Unit, modifier: Modifier = Modifier) {
    Column(modifier.padding(28.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            Modifier
                .size(96.dp)
                .clip(CircleShape)
                .background(CpColors.PanelElevated)
                .border(1.dp, CpColors.Stroke, CircleShape),
            contentAlignment = Alignment.Center
        ) {
            Icon(
                Icons.Rounded.Brush,
                contentDescription = null,
                tint = CpColors.Accent.copy(alpha = 0.75f),
                modifier = Modifier.size(44.dp)
            )
        }
        Spacer(Modifier.height(18.dp))
        Text(
            "还没有作品",
            color = CpColors.TextPrimary,
            fontSize = 17.sp,
            fontWeight = FontWeight.SemiBold
        )
        Spacer(Modifier.height(6.dp))
        Text(
            "点击下方按钮创建第一幅作品，开始你的数字画本",
            color = CpColors.TextMuted,
            fontSize = 12.sp
        )
        Spacer(Modifier.height(18.dp))
        Row(
            Modifier
                .clip(RoundedCornerShape(12.dp))
                .background(CpColors.AccentDim)
                .border(1.dp, CpColors.Accent.copy(alpha = 0.55f), RoundedCornerShape(12.dp))
                .clickable(onClick = onNew)
                .padding(horizontal = 18.dp, vertical = 11.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Icon(
                Icons.Rounded.Add,
                contentDescription = null,
                tint = CpColors.Accent,
                modifier = Modifier.size(18.dp)
            )
            Spacer(Modifier.width(5.dp))
            Text(
                "创建第一幅作品",
                color = Color(0xFFCCFBF1),
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold
            )
        }
    }
}

@Composable
private fun ProjectCard(
    entry: ProjectEntry,
    compact: Boolean,
    exporting: Boolean,
    onOpen: () -> Unit,
    onRename: () -> Unit,
    onDuplicate: () -> Unit,
    onExport: () -> Unit,
    onExportPsd: () -> Unit,
    onDelete: () -> Unit
) {
    var menuOpen by remember { mutableStateOf(false) }
    val thumb by produceState<ImageBitmap?>(initialValue = null, entry.path, entry.modifiedAt) {
        value = withContext(Dispatchers.IO) {
            ProjectStore.thumbnail(entry.path)?.let { bytes ->
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            }
        }
    }
    val dateLabel = remember(entry.modifiedAt) {
        SimpleDateFormat("MM-dd HH:mm", Locale.getDefault()).format(Date(entry.modifiedAt))
    }

    Column(Modifier.fillMaxWidth()) {
        Box(
            Modifier
                .fillMaxWidth()
                .aspectRatio(1f)
                .clip(RoundedCornerShape(14.dp))
                .background(CpColors.PanelElevated)
                .border(1.dp, CpColors.Stroke, RoundedCornerShape(14.dp))
                .clickable(onClick = onOpen)
        ) {
            val image = thumb
            if (image != null) {
                Image(
                    bitmap = image,
                    contentDescription = entry.name,
                    contentScale = ContentScale.Crop,
                    modifier = Modifier.fillMaxSize()
                )
            } else {
                Icon(
                    Icons.Rounded.Brush,
                    contentDescription = null,
                    tint = CpColors.TextMuted,
                    modifier = Modifier.align(Alignment.Center).size(34.dp)
                )
            }
            if (exporting) {
                Box(
                    Modifier.fillMaxSize().background(Color(0x99000000)),
                    contentAlignment = Alignment.Center
                ) {
                    CircularProgressIndicator(
                        color = CpColors.Accent,
                        strokeWidth = 2.dp,
                        modifier = Modifier.size(26.dp)
                    )
                }
            }
        }
        Spacer(Modifier.height(6.dp))
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    entry.name,
                    color = CpColors.TextPrimary,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Spacer(Modifier.height(1.dp))
                Text(
                    "${entry.width}×${entry.height} · ${entry.layerCount}层",
                    color = CpColors.TextSecondary,
                    fontSize = 11.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                if (!compact) {
                    Text(
                        "${entry.dpi} DPI · $dateLabel",
                        color = CpColors.TextMuted,
                        fontSize = 10.sp,
                        maxLines = 1
                    )
                }
            }
            Box {
                IconButton(
                    onClick = { menuOpen = true },
                    modifier = Modifier.size(32.dp)
                ) {
                    Icon(
                        Icons.Rounded.MoreVert,
                        contentDescription = "工程操作",
                        tint = CpColors.TextSecondary,
                        modifier = Modifier.size(19.dp)
                    )
                }
                DropdownMenu(
                    expanded = menuOpen,
                    onDismissRequest = { menuOpen = false },
                    containerColor = CpColors.PanelElevated
                ) {
                    DropdownMenuItem(
                        text = { Text("重命名", color = CpColors.TextPrimary) },
                        onClick = { menuOpen = false; onRename() }
                    )
                    DropdownMenuItem(
                        text = { Text("复制副本", color = CpColors.TextPrimary) },
                        onClick = { menuOpen = false; onDuplicate() }
                    )
                    DropdownMenuItem(
                        text = { Text("导出 PNG 到相册", color = CpColors.TextPrimary) },
                        leadingIcon = {
                            Icon(
                                Icons.Rounded.FileDownload,
                                contentDescription = null,
                                tint = CpColors.TextSecondary,
                                modifier = Modifier.size(17.dp)
                            )
                        },
                        onClick = { menuOpen = false; onExport() }
                    )
                    DropdownMenuItem(
                        text = { Text("导出 PSD 到下载", color = CpColors.TextPrimary) },
                        leadingIcon = {
                            Icon(
                                Icons.Rounded.FileDownload,
                                contentDescription = null,
                                tint = CpColors.TextSecondary,
                                modifier = Modifier.size(17.dp)
                            )
                        },
                        onClick = { menuOpen = false; onExportPsd() }
                    )
                    DropdownMenuItem(
                        text = { Text("删除工程", color = CpColors.Danger) },
                        leadingIcon = {
                            Icon(
                                Icons.Rounded.Delete,
                                contentDescription = null,
                                tint = CpColors.Danger,
                                modifier = Modifier.size(17.dp)
                            )
                        },
                        onClick = { menuOpen = false; onDelete() }
                    )
                }
            }
        }
    }
}

@Composable
private fun RenameDialog(
    initial: String,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit
) {
    var text by remember { mutableStateOf(initial) }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = CpColors.PanelSolid,
        titleContentColor = CpColors.TextPrimary,
        title = { Text("重命名工程") },
        text = {
            OutlinedTextField(
                value = text,
                onValueChange = { if (it.length <= 48) text = it },
                singleLine = true,
                placeholder = { Text("工程名称", color = CpColors.TextMuted) },
                modifier = Modifier.fillMaxWidth()
            )
        },
        confirmButton = {
            TextButton(
                onClick = { if (text.isNotBlank()) onConfirm(text.trim()) },
                enabled = text.isNotBlank()
            ) {
                Text("确定", fontWeight = FontWeight.SemiBold)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("取消", color = CpColors.TextSecondary)
            }
        }
    )
}

@Composable
private fun NewCanvasDialog(
    compact: Boolean,
    busy: Boolean,
    onDismiss: () -> Unit,
    onCreate: (width: Int, height: Int, dpi: Int, bgColor: Int, name: String) -> Unit
) {
    val context = LocalContext.current
    val presets = remember {
        val dm = context.resources.displayMetrics
        val sw = dm.widthPixels.coerceAtLeast(1)
        val sh = dm.heightPixels.coerceAtLeast(1)
        val portrait = sh >= sw
        val ratio = if (portrait) sh.toFloat() / sw else sw.toFloat() / sh
        val longEdge = 2048
        val shortEdge = (longEdge / ratio).roundToInt().coerceIn(256, 4096)
        val screenW = if (portrait) shortEdge else longEdge
        val screenH = if (portrait) longEdge else shortEdge
        listOf(
            CanvasPreset("屏幕比例", screenW, screenH, 300),
            CanvasPreset("2048×2048 正方形", 2048, 2048, 300),
            CanvasPreset("A4 300DPI", 2480, 3508, 300),
            CanvasPreset("16:9 横屏", 2048, 1152, 300)
        )
    }
    var selectedPreset by remember { mutableIntStateOf(0) }
    var widthText by remember { mutableStateOf(presets[0].width.toString()) }
    var heightText by remember { mutableStateOf(presets[0].height.toString()) }
    var dpi by remember { mutableIntStateOf(presets[0].dpi) }
    var bgColor by remember { mutableIntStateOf(PaperPresets.first().argb) }
    var name by remember { mutableStateOf("未命名作品") }

    val width = widthText.toIntOrNull()
    val height = heightText.toIntOrNull()
    val sizeOk = width != null && height != null && width in 256..4096 && height in 256..4096
    val estBytes = if (sizeOk) ProjectStore.estimateMemoryBytes(width!!, height!!) else 0L
    val budget = remember { ProjectStore.safeBudgetBytes() }
    val overBudget = sizeOk && estBytes > budget

    Dialog(onDismissRequest = { if (!busy) onDismiss() }) {
        Surface(
            modifier = Modifier
                .fillMaxWidth()
                .widthIn(max = 480.dp),
            shape = RoundedCornerShape(20.dp),
            color = CpColors.PanelSolid,
            border = BorderStroke(1.dp, CpColors.Stroke),
            shadowElevation = 20.dp
        ) {
            Column(
                Modifier
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 18.dp, vertical = 16.dp)
            ) {
                Text(
                    "新建画布",
                    color = CpColors.TextPrimary,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Bold
                )
                Spacer(Modifier.height(12.dp))

                Text("尺寸预设", color = CpColors.TextSecondary, fontSize = 12.sp)
                Spacer(Modifier.height(6.dp))
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (row in 0 until 2) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            for (col in 0 until 2) {
                                val idx = row * 2 + col
                                val preset = presets[idx]
                                val selected = selectedPreset == idx
                                Column(
                                    Modifier
                                        .weight(1f)
                                        .clip(RoundedCornerShape(10.dp))
                                        .background(if (selected) CpColors.AccentDim else CpColors.PanelElevated)
                                        .border(
                                            1.dp,
                                            if (selected) CpColors.Accent.copy(alpha = 0.7f) else CpColors.Stroke,
                                            RoundedCornerShape(10.dp)
                                        )
                                        .clickable(enabled = !busy) {
                                            selectedPreset = idx
                                            widthText = preset.width.toString()
                                            heightText = preset.height.toString()
                                            dpi = preset.dpi
                                        }
                                        .padding(horizontal = 10.dp, vertical = 8.dp)
                                ) {
                                    Text(
                                        preset.label,
                                        color = if (selected) Color(0xFFCCFBF1) else CpColors.TextPrimary,
                                        fontSize = 12.sp,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1
                                    )
                                    Text(
                                        "${preset.width}×${preset.height}",
                                        color = CpColors.TextMuted,
                                        fontSize = 10.sp
                                    )
                                }
                            }
                        }
                    }
                }

                Spacer(Modifier.height(12.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(
                        value = widthText,
                        onValueChange = {
                            widthText = it.filter { ch -> ch.isDigit() }.take(4)
                            selectedPreset = -1
                        },
                        label = { Text("宽度 px") },
                        singleLine = true,
                        enabled = !busy,
                        isError = width != null && (width < 256 || width > 4096),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.weight(1f)
                    )
                    OutlinedTextField(
                        value = heightText,
                        onValueChange = {
                            heightText = it.filter { ch -> ch.isDigit() }.take(4)
                            selectedPreset = -1
                        },
                        label = { Text("高度 px") },
                        singleLine = true,
                        enabled = !busy,
                        isError = height != null && (height < 256 || height > 4096),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.weight(1f)
                    )
                }
                Text(
                    "宽高范围 256 ~ 4096 px（步进 1px）",
                    color = CpColors.TextMuted,
                    fontSize = 10.sp,
                    modifier = Modifier.padding(top = 3.dp, start = 2.dp)
                )

                Spacer(Modifier.height(12.dp))
                Text("DPI", color = CpColors.TextSecondary, fontSize = 12.sp)
                Spacer(Modifier.height(6.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (option in listOf(72, 150, 300)) {
                        val selected = dpi == option
                        Box(
                            Modifier
                                .clip(RoundedCornerShape(9.dp))
                                .background(if (selected) CpColors.AccentDim else CpColors.PanelElevated)
                                .border(
                                    1.dp,
                                    if (selected) CpColors.Accent.copy(alpha = 0.7f) else CpColors.Stroke,
                                    RoundedCornerShape(9.dp)
                                )
                                .clickable(enabled = !busy) { dpi = option }
                                .padding(horizontal = 16.dp, vertical = 7.dp)
                        ) {
                            Text(
                                "$option DPI",
                                color = if (selected) Color(0xFFCCFBF1) else CpColors.TextSecondary,
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium
                            )
                        }
                    }
                }

                Spacer(Modifier.height(12.dp))
                Text("纸张底色", color = CpColors.TextSecondary, fontSize = 12.sp)
                Spacer(Modifier.height(6.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PaperPresets.forEach { preset ->
                        val selected = bgColor == preset.argb
                        Column(
                            horizontalAlignment = Alignment.CenterHorizontally,
                            modifier = Modifier.clickable(enabled = !busy) { bgColor = preset.argb }
                        ) {
                            Box(
                                Modifier
                                    .size(34.dp)
                                    .clip(CircleShape)
                                    .background(Color(preset.argb))
                                    .border(
                                        if (selected) 2.5.dp else 1.dp,
                                        if (selected) CpColors.Accent else CpColors.Stroke,
                                        CircleShape
                                    )
                            )
                            Spacer(Modifier.height(2.dp))
                            Text(
                                preset.label,
                                color = if (selected) CpColors.Accent else CpColors.TextMuted,
                                fontSize = 10.sp
                            )
                        }
                    }
                }

                Spacer(Modifier.height(12.dp))
                OutlinedTextField(
                    value = name,
                    onValueChange = { if (it.length <= 48) name = it },
                    label = { Text("作品名称") },
                    singleLine = true,
                    enabled = !busy,
                    modifier = Modifier.fillMaxWidth()
                )

                Spacer(Modifier.height(10.dp))
                val memText = if (sizeOk) {
                    "预计内存占用: ${ProjectStore.memoryLabel(estBytes)}（安全阈值 ${ProjectStore.memoryLabel(budget)}）"
                } else {
                    "请输入 256 ~ 4096 之间的宽高"
                }
                Text(
                    memText,
                    color = if (!sizeOk || overBudget) CpColors.Danger else CpColors.TextMuted,
                    fontSize = 11.sp
                )
                if (overBudget) {
                    Spacer(Modifier.height(4.dp))
                    Text(
                        "画布尺寸超过当前设备安全内存阈值，请缩小尺寸后再创建。",
                        color = CpColors.Danger,
                        fontSize = 11.sp,
                        fontWeight = FontWeight.Medium
                    )
                }

                Spacer(Modifier.height(14.dp))
                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.End,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    if (!compact) {
                        Spacer(Modifier.weight(1f))
                    }
                    TextButton(onClick = { if (!busy) onDismiss() }, enabled = !busy) {
                        Text("取消", color = CpColors.TextSecondary)
                    }
                    Spacer(Modifier.width(6.dp))
                    Box(
                        Modifier
                            .clip(RoundedCornerShape(10.dp))
                            .background(
                                if (sizeOk && !overBudget && !busy) CpColors.AccentDim else Color(0x0AFFFFFF)
                            )
                            .border(
                                1.dp,
                                if (sizeOk && !overBudget && !busy) CpColors.Accent.copy(alpha = 0.6f) else Color.Transparent,
                                RoundedCornerShape(10.dp)
                            )
                            .clickable(enabled = sizeOk && !overBudget && !busy) {
                                onCreate(width!!, height!!, dpi, bgColor, name.trim().ifBlank { "未命名作品" })
                            }
                            .padding(horizontal = 18.dp, vertical = 9.dp)
                    ) {
                        Text(
                            if (busy) "创建中…" else "创建",
                            color = if (sizeOk && !overBudget && !busy) Color(0xFFCCFBF1) else CpColors.TextMuted,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                    }
                }
            }
        }
    }
}