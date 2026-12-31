package com.conipainter.app.ui

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.Base64
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectDragGesturesAfterLongPress
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.FileOpen
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInRoot
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.FileProvider
import com.conipainter.app.engine.BrushDescriptorUi
import com.conipainter.app.engine.BrushGroupUi
import com.conipainter.app.engine.BrushItemUi
import com.conipainter.app.engine.DynamicMappingUi
import com.conipainter.app.engine.EngineController
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import java.io.File
import java.io.FileOutputStream
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt
import kotlin.math.sin

private val BRUSH_CATEGORIES = listOf("素描", "水墨", "水彩", "油画", "粉彩", "喷枪", "特效", "橡皮")

private fun copyUriToCacheFile(context: Context, uri: Uri, prefix: String): String? {
    return try {
        val dir = File(context.cacheDir, "brushes").apply { mkdirs() }
        val file = File(dir, prefix + "_" + System.currentTimeMillis() + ".conibrush")
        val stream = context.contentResolver.openInputStream(uri) ?: return null
        stream.use { input ->
            FileOutputStream(file).use { output -> input.copyTo(output) }
        }
        file.absolutePath
    } catch (_: Throwable) {
        null
    }
}

private fun uriToPngPath(context: Context, uri: Uri): String? {
    return try {
        val stream = context.contentResolver.openInputStream(uri) ?: return null
        val bitmap = stream.use { input -> BitmapFactory.decodeStream(input) } ?: return null
        val dir = File(context.cacheDir, "dab_imports").apply { mkdirs() }
        val file = File(dir, "src_" + System.currentTimeMillis() + ".png")
        FileOutputStream(file).use { out -> bitmap.compress(Bitmap.CompressFormat.PNG, 100, out) }
        bitmap.recycle()
        file.absolutePath
    } catch (_: Throwable) {
        null
    }
}

@Composable
private fun rememberBrushThumb(item: BrushItemUi): ImageBitmap? {
    val bmp by produceState<ImageBitmap?>(null, item.uuid, item.thumbnailPngBase64) {
        if (item.thumbnailPngBase64.isNotBlank()) {
            value = withContext(Dispatchers.Default) {
                try {
                    val bytes = Base64.decode(item.thumbnailPngBase64, Base64.DEFAULT)
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
                } catch (_: Throwable) {
                    null
                }
            }
        }
    }
    return bmp
}

// ============================================================================
// FR-701 笔刷库：左分类导航 + 右侧波形卡片 + 自定义分组拖拽 + .conibrush 导入导出
// ============================================================================

@Composable
fun BrushLibraryV07Panel(
    controller: EngineController,
    compact: Boolean,
    onClose: () -> Unit,
    onOpenStudio: (String) -> Unit,
    modifier: Modifier = Modifier
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = controller.state
    val items = controller.brushItems
    val groups = controller.brushGroups

    LaunchedEffect(Unit) { controller.refreshBrushLibrary() }
    LaunchedEffect(state.brushLibraryVersion) { controller.refreshBrushLibrary() }

    var selectedFilter by remember { mutableStateOf("cat:素描") }
    var panelOrigin by remember { mutableStateOf(Offset.Zero) }
    val navBounds = remember { mutableStateMapOf<String, androidx.compose.ui.geometry.Rect>() }

    var draggingBrush by remember { mutableStateOf<BrushItemUi?>(null) }
    var dragRootPos by remember { mutableStateOf<Offset?>(null) }
    var dropTarget by remember { mutableStateOf<String?>(null) }

    var groupDialogMode by remember { mutableStateOf<String?>(null) }
    var groupDialogName by remember { mutableStateOf("") }
    var cardMenuUuid by remember { mutableStateOf<String?>(null) }
    var groupMenuId by remember { mutableStateOf<String?>(null) }

    fun mixUuidsForFilter(filter: String): List<String> = when {
        filter == "all" -> items.map { it.uuid }
        filter.startsWith("group:") -> {
            val gid = filter.removePrefix("group:")
            items.filter { it.groupId == gid }.map { it.uuid }
        }
        filter.startsWith("cat:") -> {
            val cat = filter.removePrefix("cat:")
            items.filter { it.category == cat }.map { it.uuid }
        }
        else -> emptyList()
    }

    fun sharePack(uuids: List<String>, label: String) {
        if (uuids.isEmpty()) {
            Toast.makeText(context, "没有可导出的笔刷", Toast.LENGTH_SHORT).show()
            return
        }
        scope.launch {
            val result = withContext(Dispatchers.IO) {
                val dir = File(context.cacheDir, "brushes").apply { mkdirs() }
                val safe = label.replace(Regex("[^A-Za-z0-9_\\-\\u4e00-\\u9fa5]"), "_").ifBlank { "brushes" }
                val file = File(dir, "coni_" + safe + "_" + System.currentTimeMillis() + ".conibrush")
                val ok = controller.exportBrushPack(uuids, file.absolutePath)
                ok to file
            }
            val (ok, file) = result
            if (!ok) {
                Toast.makeText(context, "导出笔刷包失败", Toast.LENGTH_SHORT).show()
                return@launch
            }
            try {
                val uri = FileProvider.getUriForFile(context, context.packageName + ".fileprovider", file)
                val send = Intent(Intent.ACTION_SEND).apply {
                    type = "application/x-conibrush"
                    putExtra(Intent.EXTRA_STREAM, uri)
                    putExtra(Intent.EXTRA_SUBJECT, "ConiPainter 笔刷包")
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                context.startActivity(Intent.createChooser(send, "分享笔刷包"))
            } catch (_: Throwable) {
                Toast.makeText(context, "无法打开分享面板", Toast.LENGTH_SHORT).show()
            }
        }
    }

    val importLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            scope.launch {
                val path = withContext(Dispatchers.IO) { copyUriToCacheFile(context, uri, "import") }
                if (path == null) {
                    Toast.makeText(context, "无法读取笔刷包", Toast.LENGTH_SHORT).show()
                    return@launch
                }
                val count = withContext(Dispatchers.IO) { controller.importBrushPack(path) }
                controller.refreshBrushLibrary()
                controller.brushImportEpoch++
                controller.refresh()
                if (count > 0) {
                    Toast.makeText(context, "已导入 " + count + " 款笔刷", Toast.LENGTH_SHORT).show()
                } else {
                    Toast.makeText(context, "笔刷包损坏或版本不兼容，未修改笔刷库", Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    val filtered = when {
        selectedFilter.startsWith("group:") -> {
            val gid = selectedFilter.removePrefix("group:")
            items.filter { it.groupId == gid }
        }
        selectedFilter.startsWith("cat:") -> items.filter { it.category == selectedFilter.removePrefix("cat:") }
        else -> items
    }

    Box(
        modifier
            .fillMaxSize()
            .onGloballyPositioned { panelOrigin = it.positionInRoot() }
    ) {
        Column(Modifier.fillMaxSize()) {
            // header
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("笔刷库", color = CpColors.TextPrimary, fontSize = 15.sp, fontWeight = FontWeight.SemiBold)
                Spacer(Modifier.width(6.dp))
                Text(items.size.toString() + "款", color = CpColors.TextMuted, fontSize = 11.sp)
                Spacer(Modifier.weight(1f))
                LibraryIconButton(Icons.Rounded.FileOpen, "导入笔刷包") {
                    try { importLauncher.launch(arrayOf("*/*")) } catch (_: Throwable) {}
                }
                LibraryIconButton(Icons.Rounded.Share, "导出当前分组笔刷包") {
                    val label = when {
                        selectedFilter.startsWith("group:") ->
                            groups.firstOrNull { it.id == selectedFilter.removePrefix("group:") }?.name ?: "group"
                        selectedFilter.startsWith("cat:") -> selectedFilter.removePrefix("cat:")
                        else -> "all"
                    }
                    sharePack(mixUuidsForFilter(selectedFilter), label)
                }
                Row(
                    Modifier
                        .clip(RoundedCornerShape(9.dp))
                        .background(Color(0x16FFFFFF))
                        .clickable(onClick = onClose)
                        .padding(horizontal = 8.dp, vertical = 5.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Icon(Icons.Rounded.Close, "收起笔刷库", tint = CpColors.TextSecondary, modifier = Modifier.size(14.dp))
                    Spacer(Modifier.width(2.dp))
                    Text("收起", color = CpColors.TextSecondary, fontSize = 11.sp, fontWeight = FontWeight.Medium)
                }
            }
            Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))

            Row(Modifier.fillMaxSize()) {
                // left category / group navigation
                Column(
                    Modifier
                        .width(74.dp)
                        .fillMaxHeight()
                        .background(Color(0x14000000))
                        .verticalScroll(rememberScrollState())
                        .padding(vertical = 4.dp)
                ) {
                    NavEntry(
                        label = "全部",
                        selected = selectedFilter == "all",
                        highlighted = dropTarget == "all",
                        icon = "全",
                        onClick = { selectedFilter = "all" },
                        onGloballyPositioned = { navBounds["all"] = it.boundsInRoot() }
                    )
                    BRUSH_CATEGORIES.forEach { cat ->
                        val key = "cat:" + cat
                        NavEntry(
                            label = cat,
                            selected = selectedFilter == key,
                            highlighted = dropTarget == key,
                            icon = cat.take(1),
                            onClick = { selectedFilter = key },
                            onGloballyPositioned = { navBounds[key] = it.boundsInRoot() }
                        )
                    }
                    Spacer(Modifier.height(4.dp))
                    Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)).padding(horizontal = 8.dp))
                    Text(
                        "分组",
                        color = CpColors.TextMuted,
                        fontSize = 9.sp,
                        modifier = Modifier.padding(start = 8.dp, top = 6.dp, bottom = 2.dp)
                    )
                    groups.forEach { g ->
                        val key = "group:" + g.id
                        Box {
                            NavEntry(
                                label = g.name,
                                selected = selectedFilter == key,
                                highlighted = dropTarget == key,
                                icon = "组",
                                showMenu = true,
                                onClick = { selectedFilter = key },
                                onMenuClick = { groupMenuId = g.id },
                                onGloballyPositioned = { navBounds[key] = it.boundsInRoot() }
                            )
                            DropdownMenu(
                                expanded = groupMenuId == g.id,
                                onDismissRequest = { groupMenuId = null },
                                containerColor = CpColors.PanelElevated
                            ) {
                                DropdownMenuItem(
                                    text = { Text("导出笔刷包", color = CpColors.TextPrimary, fontSize = 12.sp) },
                                    onClick = {
                                        groupMenuId = null
                                        sharePack(items.filter { it.groupId == g.id }.map { it.uuid }, g.name)
                                    }
                                )
                                DropdownMenuItem(
                                    text = { Text("重命名分组", color = CpColors.TextPrimary, fontSize = 12.sp) },
                                    onClick = {
                                        groupMenuId = null
                                        groupDialogName = g.name
                                        groupDialogMode = "rename:" + g.id
                                    }
                                )
                                DropdownMenuItem(
                                    text = { Text("删除分组", color = Color(0xFFF87171), fontSize = 12.sp) },
                                    onClick = {
                                        groupMenuId = null
                                        controller.deleteBrushGroup(g.id)
                                        if (selectedFilter == key) selectedFilter = "all"
                                    }
                                )
                            }
                        }
                    }
                    // [+] 新建分组
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 6.dp, vertical = 4.dp)
                            .clip(RoundedCornerShape(8.dp))
                            .background(Color(0x1AFFFFFF))
                            .clickable {
                                groupDialogName = ""
                                groupDialogMode = "new"
                            }
                            .padding(vertical = 6.dp),
                        horizontalArrangement = Arrangement.Center,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(Icons.Rounded.Add, "新建分组", tint = CpColors.Accent, modifier = Modifier.size(14.dp))
                        Spacer(Modifier.width(2.dp))
                        Text("新建", color = CpColors.Accent, fontSize = 10.sp, fontWeight = FontWeight.Medium)
                    }
                }

                // right waveform cards
                Column(
                    Modifier
                        .weight(1f)
                        .fillMaxHeight()
                        .background(Color(0x1A000000))
                ) {
                    val activeGroupName = if (selectedFilter.startsWith("group:")) {
                        groups.firstOrNull { it.id == selectedFilter.removePrefix("group:") }?.name ?: ""
                    } else ""
                    if (selectedFilter.startsWith("group:")) {
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 5.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(
                                activeGroupName + " · " + filtered.size + "款",
                                color = CpColors.TextSecondary,
                                fontSize = 11.sp,
                                modifier = Modifier.weight(1f)
                            )
                            Text(
                                "导出笔刷包",
                                color = CpColors.Accent,
                                fontSize = 11.sp,
                                fontWeight = FontWeight.Medium,
                                modifier = Modifier
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(CpColors.AccentDim)
                                    .clickable {
                                        sharePack(
                                            filtered.map { it.uuid },
                                            activeGroupName.ifBlank { "group" }
                                        )
                                    }
                                    .padding(horizontal = 8.dp, vertical = 4.dp)
                            )
                        }
                    }
                    if (filtered.isEmpty()) {
                        Box(
                            Modifier.fillMaxSize().padding(12.dp),
                            contentAlignment = Alignment.Center
                        ) {
                            Text(
                                if (selectedFilter.startsWith("group:")) {
                                    "该分组暂无笔刷\n长按右侧笔刷卡片拖到左侧分组"
                                } else {
                                    "笔刷加载中…"
                                },
                                color = CpColors.TextMuted,
                                fontSize = 11.sp,
                                textAlign = TextAlign.Center
                            )
                        }
                    } else {
                        Column(
                            Modifier
                                .fillMaxSize()
                                .verticalScroll(rememberScrollState())
                                .padding(horizontal = 7.dp, vertical = 7.dp),
                            verticalArrangement = Arrangement.spacedBy(7.dp)
                        ) {
                            filtered.chunked(3).forEach { rowItems ->
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.spacedBy(7.dp)
                                ) {
                                    rowItems.forEach { item ->
                                        BrushV07Card(
                                            item = item,
                                            selected = item.uuid == controller.brushSelectedUuid,
                                            menuOpen = cardMenuUuid == item.uuid,
                                            groups = groups,
                                            onMenuOpenChange = { open ->
                                                cardMenuUuid = if (open) item.uuid else null
                                            },
                                            onClick = { controller.selectBrushUuid(item.uuid) },
                                            onEdit = { onOpenStudio(item.uuid) },
                                            onDuplicate = {
                                                cardMenuUuid = null
                                                val newUuid = controller.duplicateBrush(item.uuid)
                                                if (newUuid != null) controller.selectBrushUuid(newUuid)
                                            },
                                            onDelete = {
                                                cardMenuUuid = null
                                                controller.deleteCustomBrush(item.uuid)
                                            },
                                            onMoveToGroup = { gid ->
                                                cardMenuUuid = null
                                                controller.assignBrushGroup(item.uuid, gid)
                                            },
                                            onExport = {
                                                cardMenuUuid = null
                                                sharePack(listOf(item.uuid), item.name)
                                            },
                                            onDragStartRoot = { rootPos ->
                                                draggingBrush = item
                                                dragRootPos = rootPos
                                            },
                                            onDragRoot = { rootPos ->
                                                dragRootPos = rootPos
                                                dropTarget = navBounds.entries
                                                    .firstOrNull { it.value.contains(rootPos) }
                                                    ?.key
                                            },
                                            onDragEnd = {
                                                val target = dropTarget
                                                if (draggingBrush?.uuid == item.uuid && target != null) {
                                                    if (target.startsWith("group:")) {
                                                        controller.assignBrushGroup(
                                                            item.uuid,
                                                            target.removePrefix("group:")
                                                        )
                                                    } else {
                                                        controller.assignBrushGroup(item.uuid, null)
                                                    }
                                                }
                                                draggingBrush = null
                                                dragRootPos = null
                                                dropTarget = null
                                            },
                                            modifier = Modifier.weight(1f)
                                        )
                                    }
                                    repeat(3 - rowItems.size) { Spacer(Modifier.weight(1f)) }
                                }
                            }
                        }
                    }
                }
            }
        }

        // drag ghost overlay
        val ghost = draggingBrush
        val rootPos = dragRootPos
        if (ghost != null && rootPos != null) {
            val local = rootPos - panelOrigin
            Box(
                Modifier
                    .offset { IntOffset(local.x.roundToInt() - 42, local.y.roundToInt() - 30) }
                    .zIndex(20f)
                    .clip(RoundedCornerShape(10.dp))
                    .background(CpColors.AccentDim)
                    .border(1.dp, CpColors.Accent, RoundedCornerShape(10.dp))
                    .padding(horizontal = 10.dp, vertical = 6.dp)
            ) {
                Text(
                    ghost.name,
                    color = Color(0xFFCCFBF1),
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1
                )
            }
        }
    }

    // new / rename group dialog
    if (groupDialogMode != null) {
        AlertDialog(
            onDismissRequest = { groupDialogMode = null },
            containerColor = CpColors.PanelElevated,
            title = { Text(if (groupDialogMode == "new") "新建笔刷分组" else "重命名分组", color = CpColors.TextPrimary) },
            text = {
                OutlinedTextField(
                    value = groupDialogName,
                    onValueChange = { groupDialogName = it },
                    singleLine = true,
                    label = { Text("分组名称") }
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    val name = groupDialogName.trim()
                    when {
                        name.isEmpty() -> {}
                        groupDialogMode == "new" -> {
                            val id = controller.createBrushGroup(name)
                            if (id != null) selectedFilter = "group:" + id
                        }
                        groupDialogMode?.startsWith("rename:") == true -> {
                            controller.renameBrushGroup(groupDialogMode!!.removePrefix("rename:"), name)
                        }
                    }
                    groupDialogMode = null
                }) { Text("确定", color = CpColors.Accent) }
            },
            dismissButton = {
                TextButton(onClick = { groupDialogMode = null }) { Text("取消", color = CpColors.TextSecondary) }
            }
        )
    }
}

@Composable
private fun LibraryIconButton(icon: androidx.compose.ui.graphics.vector.ImageVector, desc: String, onClick: () -> Unit) {
    Box(
        Modifier
            .size(30.dp)
            .clip(CircleShape)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Icon(icon, desc, tint = CpColors.TextSecondary, modifier = Modifier.size(16.dp))
    }
}

@Composable
private fun NavEntry(
    label: String,
    selected: Boolean,
    highlighted: Boolean,
    icon: String,
    onClick: () -> Unit,
    onGloballyPositioned: (androidx.compose.ui.layout.LayoutCoordinates) -> Unit,
    showMenu: Boolean = false,
    onMenuClick: () -> Unit = {}
) {
    val bg = when {
        highlighted -> CpColors.Accent.copy(alpha = 0.35f)
        selected -> CpColors.AccentDim
        else -> Color.Transparent
    }
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 2.dp)
            .clip(RoundedCornerShape(9.dp))
            .background(bg)
            .border(
                1.dp,
                if (highlighted) CpColors.Accent else Color.Transparent,
                RoundedCornerShape(9.dp)
            )
            .onGloballyPositioned(onGloballyPositioned)
            .clickable(onClick = onClick)
            .padding(horizontal = 4.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(
            Modifier
                .size(20.dp)
                .clip(RoundedCornerShape(6.dp))
                .background(if (selected) CpColors.Accent.copy(alpha = 0.25f) else Color(0x1FFFFFFF)),
            contentAlignment = Alignment.Center
        ) {
            Text(icon, color = if (selected) Color(0xFFCCFBF1) else CpColors.TextSecondary, fontSize = 9.sp)
        }
        Spacer(Modifier.width(3.dp))
        Text(
            label,
            color = if (selected || highlighted) Color(0xFFCCFBF1) else CpColors.TextSecondary,
            fontSize = 9.sp,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f)
        )
        if (showMenu) {
            Icon(
                Icons.Rounded.MoreVert,
                "分组菜单",
                tint = CpColors.TextMuted,
                modifier = Modifier
                    .size(16.dp)
                    .clip(CircleShape)
                    .clickable(onClick = onMenuClick)
            )
        }
    }
}

@Composable
private fun BrushV07Card(
    item: BrushItemUi,
    selected: Boolean,
    menuOpen: Boolean,
    groups: List<BrushGroupUi>,
    onMenuOpenChange: (Boolean) -> Unit,
    onClick: () -> Unit,
    onEdit: () -> Unit,
    onDuplicate: () -> Unit,
    onDelete: () -> Unit,
    onMoveToGroup: (String?) -> Unit,
    onExport: () -> Unit,
    onDragStartRoot: (Offset) -> Unit,
    onDragRoot: (Offset) -> Unit,
    onDragEnd: () -> Unit,
    modifier: Modifier = Modifier
) {
    val thumb = rememberBrushThumb(item)
    var cardOriginRoot by remember { mutableStateOf(Offset.Zero) }
    val currentOnDragStart by rememberUpdatedState(onDragStartRoot)
    val currentOnDrag by rememberUpdatedState(onDragRoot)
    val currentOnDragEnd by rememberUpdatedState(onDragEnd)
    val currentOnClick by rememberUpdatedState(onClick)
    val currentOnEdit by rememberUpdatedState(onEdit)
    val shape = RoundedCornerShape(11.dp)
    Box(
        modifier
            .height(100.dp)
            .onGloballyPositioned { coords ->
                cardOriginRoot = coords.positionInRoot()
            }
            .clip(shape)
            .background(if (selected) CpColors.AccentDim else Color(0x12FFFFFF))
            .border(
                1.dp,
                if (selected) CpColors.Accent.copy(alpha = 0.85f) else Color(0x1FFFFFFF),
                shape
            )
            .pointerInput(item.uuid) {
                detectTapGestures(
                    onTap = { currentOnClick() },
                    onDoubleTap = { currentOnEdit() }
                )
            }
            .pointerInput(item.uuid) {
                detectDragGesturesAfterLongPress(
                    onDragStart = { offset ->
                        currentOnDragStart(cardOriginRoot + offset)
                    },
                    onDrag = { change, _ ->
                        change.consume()
                        currentOnDrag(cardOriginRoot + change.position)
                    },
                    onDragEnd = { currentOnDragEnd() },
                    onDragCancel = { currentOnDragEnd() }
                )
            }
    ) {
        Column(
            Modifier
                .fillMaxSize()
                .padding(4.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(46.dp)
                    .clip(RoundedCornerShape(7.dp))
                    .background(Color(0xFF1B1F27))
            ) {
                if (thumb != null) {
                    Image(
                        bitmap = thumb,
                        contentDescription = item.name,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize()
                    )
                } else {
                    BrushStrokeThumbnail(0, Modifier.fillMaxSize())
                }
            }
            Spacer(Modifier.height(3.dp))
            Text(
                item.name,
                color = if (selected) Color(0xFFCCFBF1) else CpColors.TextPrimary,
                fontSize = 9.sp,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    (!item.isBuiltIn).let { custom -> if (custom) "自定义" else item.category } +
                        " · " + item.defaultSize.roundToInt() + "px",
                    color = CpColors.TextMuted,
                    fontSize = 7.sp,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                Text(
                    "编辑",
                    color = CpColors.Accent,
                    fontSize = 8.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier
                        .clip(RoundedCornerShape(5.dp))
                        .background(CpColors.AccentDim)
                        .clickable(onClick = onEdit)
                        .padding(horizontal = 4.dp, vertical = 1.dp)
                )
            }
        }
        // orange modified dot (FR-702)
        if (item.isModified) {
            Box(
                Modifier
                    .align(Alignment.TopStart)
                    .padding(5.dp)
                    .size(8.dp)
                    .clip(CircleShape)
                    .background(Color(0xFFFB923C))
            )
        }
        // per-brush menu button
        Box(
            Modifier
                .align(Alignment.TopEnd)
                .padding(2.dp)
                .size(20.dp)
                .clip(CircleShape)
                .background(Color(0x66000000))
                .clickable { onMenuOpenChange(true) },
            contentAlignment = Alignment.Center
        ) {
            Icon(Icons.Rounded.MoreVert, "笔刷菜单", tint = Color.White, modifier = Modifier.size(13.dp))
            DropdownMenu(
                expanded = menuOpen,
                onDismissRequest = { onMenuOpenChange(false) },
                containerColor = CpColors.PanelElevated
            ) {
                DropdownMenuItem(
                    text = { Text("编辑笔刷", color = CpColors.TextPrimary, fontSize = 12.sp) },
                    onClick = { onMenuOpenChange(false); onEdit() }
                )
                DropdownMenuItem(
                    text = { Text("复制笔刷", color = CpColors.TextPrimary, fontSize = 12.sp) },
                    onClick = { onMenuOpenChange(false); onDuplicate() }
                )
                DropdownMenuItem(
                    text = { Text("导出笔刷包", color = CpColors.TextPrimary, fontSize = 12.sp) },
                    onClick = { onMenuOpenChange(false); onExport() }
                )
                if (groups.isNotEmpty()) {
                    DropdownMenuItem(
                        text = { Text("移出分组", color = CpColors.TextPrimary, fontSize = 12.sp) },
                        onClick = { onMenuOpenChange(false); onMoveToGroup(null) }
                    )
                    groups.forEach { g ->
                        DropdownMenuItem(
                            text = { Text("移动到「" + g.name + "」", color = CpColors.TextPrimary, fontSize = 12.sp) },
                            onClick = { onMenuOpenChange(false); onMoveToGroup(g.id) }
                        )
                    }
                }
                if (!item.isBuiltIn) {
                    DropdownMenuItem(
                        text = { Text("删除自定义笔刷", color = Color(0xFFF87171), fontSize = 12.sp) },
                        onClick = { onMenuOpenChange(false); onDelete() }
                    )
                }
            }
        }
    }
}

// ============================================================================
// FR-702 Brush Studio: 6 维度编辑器 + 顶部 110~140dp 实时压感/速度/倾斜试画板
// ============================================================================

private data class StudioTestPoint(val x: Float, val y: Float, val pressure: Float, val speed: Float)

private fun DynamicMappingUi.evalBoard(pressure: Float, speed: Float, tilt: Float, rnd: Float): Float {
    val v = 0.5f +
        pressureWeight * (pressure - 0.5f) +
        speedWeight * (speed - 0.5f) +
        tiltWeight * (tilt - 0.5f) +
        randomJitter * (rnd - 0.5f)
    return v.coerceIn(minValue.coerceIn(0f, 1f), 1f)
}

@Composable
fun BrushStudioHost(controller: EngineController, ui: PainterUiState, compact: Boolean) {
    if (!ui.brushStudioOpen) return
    val uuid = ui.brushStudioUuid ?: return
    if (compact) {
        BackHandler { ui.brushStudioOpen = false }
        Box(
            Modifier
                .fillMaxSize()
                .background(CpColors.Panel)
                .statusBarsPadding()
                .navigationBarsPadding()
        ) {
            BrushStudioContent(controller, ui, uuid, compact = true)
        }
    } else {
        Dialog(
            onDismissRequest = { ui.brushStudioOpen = false },
            properties = DialogProperties(usePlatformDefaultWidth = false)
        ) {
            Box(
                Modifier.fillMaxSize().padding(18.dp),
                contentAlignment = Alignment.Center
            ) {
                Box(
                    Modifier
                        .widthIn(max = 820.dp)
                        .fillMaxWidth()
                        .height(600.dp)
                        .clip(RoundedCornerShape(18.dp))
                        .background(CpColors.Panel)
                        .border(1.dp, CpColors.Stroke, RoundedCornerShape(18.dp))
                ) {
                    BrushStudioContent(controller, ui, uuid, compact = false)
                }
            }
        }
    }
}

@Composable
private fun BrushStudioContent(
    controller: EngineController,
    ui: PainterUiState,
    uuid: String,
    compact: Boolean
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state = controller.state
    val item = controller.brushItems.firstOrNull { it.uuid == uuid }

    var descriptor by remember(uuid) { mutableStateOf<BrushDescriptorUi?>(null) }
    var original by remember(uuid) { mutableStateOf<BrushDescriptorUi?>(null) }
    var loaded by remember(uuid) { mutableStateOf(false) }
    var selectedTab by remember(uuid) { mutableStateOf(0) }
    var strokes by remember(uuid) { mutableStateOf<List<List<StudioTestPoint>>>(emptyList()) }
    var currentStroke by remember(uuid) { mutableStateOf<List<StudioTestPoint>>(emptyList()) }
    var livePressure by remember(uuid) { mutableFloatStateOf(0f) }
    var liveSpeed by remember(uuid) { mutableFloatStateOf(0f) }
    var liveTilt by remember(uuid) { mutableFloatStateOf(0f) }
    var invertDab by remember(uuid) { mutableStateOf(false) }
    var lastDabSourcePath by remember(uuid) { mutableStateOf<String?>(null) }
    var importedDuringSession by remember(uuid) { mutableStateOf(false) }
    var importingDab by remember(uuid) { mutableStateOf(false) }

    fun loadFromController(): BrushDescriptorUi? {
        val json = controller.getBrushDescriptorJson(uuid) ?: return null
        return BrushDescriptorUi.fromJson(json)
    }

    LaunchedEffect(uuid) {
        val d = loadFromController()
        descriptor = d
        original = d
        loaded = true
    }

    val doImportDab: (String) -> Unit = { path ->
        lastDabSourcePath = path
        importingDab = true
        val invert = invertDab
        scope.launch {
            val ok = withContext(Dispatchers.IO) { controller.importCustomDabShape(uuid, path, invert) }
            withContext(Dispatchers.Main) {
                importingDab = false
                if (ok) {
                    importedDuringSession = true
                    val d = loadFromController()
                    if (d != null) descriptor = d
                    Toast.makeText(
                        context,
                        if (invert) "已导入自定义笔尖（已反相）" else "已导入自定义笔尖",
                        Toast.LENGTH_SHORT
                    ).show()
                } else {
                    Toast.makeText(context, "笔尖导入失败（需可读取的图片）", Toast.LENGTH_SHORT).show()
                }
            }
        }
    }

    val dabGalleryLauncher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) {
            scope.launch {
                val path = withContext(Dispatchers.IO) { uriToPngPath(context, uri) }
                if (path != null) doImportDab(path)
                else Toast.makeText(context, "无法读取所选图片", Toast.LENGTH_SHORT).show()
            }
        }
    }

    val setInvertAndMaybeReimport: (Boolean) -> Unit = { next ->
        invertDab = next
        val src = lastDabSourcePath
        if (src != null && importedDuringSession) {
            // One-tap invert: re-process the same source with flipped mapping.
            scope.launch {
                importingDab = true
                val ok = withContext(Dispatchers.IO) { controller.importCustomDabShape(uuid, src, next) }
                withContext(Dispatchers.Main) {
                    importingDab = false
                    if (ok) {
                        importedDuringSession = true
                        val d = loadFromController()
                        if (d != null) descriptor = d
                    }
                }
            }
        }
    }

    fun finish(cancelled: Boolean) {
        val current = descriptor ?: run { ui.brushStudioOpen = false; return }
        if (cancelled) {
            val orig = original
            if (orig != null) {
                // Roll back live edits (and any eager custom dab import) so
                // the engine active brush matches the original descriptor.
                controller.updateBrushDescriptorJson(uuid, orig.toJson().toString())
            }
        } else {
            val before = original
            if (before != null && before.toJson().toString() == current.toJson().toString()) {
                // No changes; still refresh active brush from studio descriptor.
                controller.updateActiveBrushJson(current.toJson().toString())
            } else {
                if (!controller.updateBrushDescriptorJson(uuid, current.toJson().toString())) {
                    Toast.makeText(context, "保存笔刷失败", Toast.LENGTH_SHORT).show()
                    return
                }
                controller.updateActiveBrushJson(current.toJson().toString())
            }
            if (controller.brushSelectedUuid == uuid || state.v07Active) {
                controller.selectBrushUuid(uuid)
            }
        }
        controller.refreshBrushLibrary()
        ui.brushStudioOpen = false
    }

    val applyStudioDescriptor: (BrushDescriptorUi) -> Unit = { next ->
        descriptor = next
        controller.updateActiveBrushJson(next.toJson().toString())
    }

    if (!loaded || descriptor == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Text("笔刷加载中…", color = CpColors.TextSecondary, fontSize = 13.sp)
        }
        return
    }
    val d = descriptor!!
    val dirty = original?.let { it.toJson().toString() != d.toJson().toString() } ?: false

    Column(Modifier.fillMaxSize()) {
        // header
        Row(
            Modifier
                .fillMaxWidth()
                .height(50.dp)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                "笔刷工坊",
                color = CpColors.TextPrimary,
                fontSize = 15.sp,
                fontWeight = FontWeight.SemiBold
            )
            Spacer(Modifier.width(8.dp))
            Text(
                d.name,
                color = CpColors.TextSecondary,
                fontSize = 12.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            if (dirty || item?.isModified == true) {
                Box(
                    Modifier
                        .padding(end = 6.dp)
                        .size(8.dp)
                        .clip(CircleShape)
                        .background(Color(0xFFFB923C))
                )
            }
            if (d.isBuiltIn) {
                Row(
                    Modifier
                        .clip(RoundedCornerShape(9.dp))
                        .background(Color(0x16FFFFFF))
                        .clickable {
                            controller.resetBuiltInBrush(uuid)
                            val reset = loadFromController()
                            if (reset != null) {
                                descriptor = reset
                                original = reset
                            }
                            controller.refreshBrushLibrary()
                        }
                        .padding(horizontal = 8.dp, vertical = 5.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Icon(Icons.Rounded.Refresh, "重置为出厂笔刷", tint = CpColors.TextSecondary, modifier = Modifier.size(13.dp))
                    Spacer(Modifier.width(3.dp))
                    Text("重置", color = CpColors.TextSecondary, fontSize = 11.sp)
                }
                Spacer(Modifier.width(6.dp))
            }
            Row(
                Modifier
                    .clip(RoundedCornerShape(9.dp))
                    .clickable { finish(cancelled = true) }
                    .padding(horizontal = 9.dp, vertical = 6.dp)
            ) {
                Text("取消", color = CpColors.TextSecondary, fontSize = 12.sp)
            }
            Spacer(Modifier.width(4.dp))
            Row(
                Modifier
                    .clip(RoundedCornerShape(9.dp))
                    .background(CpColors.Accent)
                    .clickable { finish(cancelled = false) }
                    .padding(horizontal = 12.dp, vertical = 6.dp)
            ) {
                Text("完成", color = Color(0xFF04201C), fontSize = 12.sp, fontWeight = FontWeight.Bold)
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))

        // 110~140dp live test board
        Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 5.dp)) {
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text("实时试画板", color = CpColors.TextSecondary, fontSize = 10.sp, fontWeight = FontWeight.Medium)
                Spacer(Modifier.width(8.dp))
                Text(
                    "压力 " + (livePressure * 100f).roundToInt() + "% · 速度 " +
                        (liveSpeed * 100f).roundToInt() + "% · 倾斜 " + liveTilt.roundToInt() + "°",
                    color = CpColors.TextMuted,
                    fontSize = 9.sp,
                    modifier = Modifier.weight(1f)
                )
                Text(
                    "清空试画",
                    color = CpColors.Accent,
                    fontSize = 10.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier
                        .clip(RoundedCornerShape(7.dp))
                        .background(CpColors.AccentDim)
                        .clickable {
                            strokes = emptyList()
                            currentStroke = emptyList()
                            livePressure = 0f
                            liveSpeed = 0f
                            liveTilt = 0f
                        }
                        .padding(horizontal = 7.dp, vertical = 3.dp)
                )
            }
            Spacer(Modifier.height(4.dp))
            Box(
                Modifier
                    .fillMaxWidth()
                    .height(118.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(Color(0xFFF6F2EA))
                    .border(1.dp, Color(0x22000000), RoundedCornerShape(12.dp))
            ) {
                val currentDescriptor by rememberUpdatedState(d)
                val currentColor by rememberUpdatedState(state.colorArgb)
                val scaleDensity = 1f
                Canvas(
                    Modifier
                        .fillMaxSize()
                        .pointerInput(Unit) {
                            detectDragGestures(
                                onDragStart = { off ->
                                    val w = size.width.coerceAtLeast(1)
                                    val h = size.height.coerceAtLeast(1)
                                    livePressure = 0.5f
                                    liveSpeed = 0f
                                    liveTilt = 0f
                                    currentStroke = listOf(
                                        StudioTestPoint(off.x / w, off.y / h, 0.5f, 0f)
                                    )
                                },
                                onDrag = { change, drag ->
                                    change.consume()
                                    val w = size.width.coerceAtLeast(1)
                                    val h = size.height.coerceAtLeast(1)
                                    val nx = change.position.x / w
                                    val ny = change.position.y / h
                                    val pressure = change.pressure.coerceIn(0.05f, 1f)
                                    val speed = (drag.getDistance() / h * 12f).coerceIn(0f, 1f)
                                    livePressure = pressure
                                    liveSpeed = speed
                                    val prev = currentStroke.lastOrNull()
                                    val pts = currentStroke + StudioTestPoint(nx, ny, pressure, speed)
                                    currentStroke = pts
                                    if (prev != null) {
                                        strokes = strokes
                                    }
                                },
                                onDragEnd = {
                                    if (currentStroke.isNotEmpty()) {
                                        strokes = strokes + listOf(currentStroke)
                                        currentStroke = emptyList()
                                    }
                                },
                                onDragCancel = {
                                    if (currentStroke.isNotEmpty()) {
                                        strokes = strokes + listOf(currentStroke)
                                        currentStroke = emptyList()
                                    }
                                }
                            )
                        }
                ) {
                    val allStrokes = if (currentStroke.isNotEmpty()) strokes + listOf(currentStroke) else strokes
                    val desc = currentDescriptor
                    val colorArgb = currentColor
                    val baseColor = if (desc.isEraser) Color(0xFFD8D2C6) else Color(colorArgb)
                    val density = scaleDensity
                    val w = size.width
                    val h = size.height
                    // v0.8: the 混色 tab paints on a red/blue board so carried
                    // pigment and the pickup direction are visible at a glance.
                    val blendBoard = selectedTab == 6
                    if (blendBoard) {
                        val strips = 72
                        for (s in 0 until strips) {
                            val t = s / (strips - 1f)
                            drawRect(
                                color = blendBoardColor(t),
                                topLeft = Offset(w * t, 0f),
                                size = Size(w / (strips - 1f) + 1f, h)
                            )
                        }
                    }
                    allStrokes.forEach { stroke ->
                        if (stroke.isEmpty()) return@forEach
                        val n = stroke.size
                        for (i in stroke.indices) {
                            val p = stroke[i]
                            val t = if (n <= 1) 0.5f else i / (n - 1).toFloat()
                            val taperStart = if (desc.taperStart > 0f) (0.25f + 0.75f * (t / desc.taperStart).coerceAtMost(1f)) else 1f
                            val taperEnd = if (desc.taperEnd > 0f) (0.25f + 0.75f * ((1f - t) / desc.taperEnd).coerceAtMost(1f)) else 1f
                            val taper = minOf(taperStart, taperEnd)
                            val speedN = p.speed.coerceIn(0f, 1f)
                            val rnd = ((i * 37 + stroke.size * 17) % 100) / 100f
                            val sizeM = desc.sizeDynamics.evalBoard(p.pressure, speedN, liveTilt / 90f, rnd)
                            val opM = desc.opacityDynamics.evalBoard(p.pressure, speedN, liveTilt / 90f, rnd)
                            val flowM = desc.flowDynamics.evalBoard(p.pressure, speedN, liveTilt / 90f, rnd)
                            val diameter = (desc.defaultSize.coerceIn(1f, 120f) * 0.62f * (h / 118f) * sizeM * taper)
                                .coerceAtLeast(1.4f * density)
                            val alpha = (opM * flowM * if (desc.isEraser) 0.85f else 0.95f).coerceIn(0.04f, 1f)
                            val cx = p.x * w
                            val cy = p.y * h
                            // Blend preview: low 补水率 keeps the sampled board
                            // colour, high 补水率 replaces it with the foreground.
                            val inkColor = if (blendBoard) {
                                lerp(
                                    blendBoardColor(p.x),
                                    baseColor,
                                    desc.blendResaturation.coerceIn(0f, 1f)
                                )
                            } else {
                                baseColor
                            }
                            val count = desc.countPerStep.coerceIn(1, 4)
                            val scatter = desc.scatterRadius.coerceIn(0f, 3f) * diameter * 0.5f
                            if (count > 1 || scatter > 0.5f) {
                                for (c in 0 until count) {
                                    val ang = (i * 1.7f + c * 2.399f)
                                    val rad = scatter * ((i * 13 + c * 7) % 10 / 10f)
                                    drawCircle(
                                        color = inkColor.copy(alpha = alpha),
                                        radius = diameter * 0.5f,
                                        center = Offset(cx + kotlin.math.cos(ang) * rad, cy + kotlin.math.sin(ang) * rad)
                                    )
                                }
                            } else if (i > 0) {
                                val prev = stroke[i - 1]
                                drawLine(
                                    color = inkColor.copy(alpha = alpha),
                                    start = Offset(prev.x * w, prev.y * h),
                                    end = Offset(cx, cy),
                                    strokeWidth = diameter * desc.roundness.coerceIn(0.15f, 1f),
                                    cap = StrokeCap.Round
                                )
                            } else {
                                drawCircle(
                                    color = inkColor.copy(alpha = alpha),
                                    radius = diameter * 0.5f,
                                    center = Offset(cx, cy)
                                )
                            }
                        }
                    }
                }
                if (strokes.isEmpty() && currentStroke.isEmpty()) {
                    Text(
                        if (selectedTab == 6) {
                            "在双色板上涂抹 · 观察颜料拾取与拖拽混色"
                        } else {
                            "在此滑动试画 · 压力/速度实时驱动动态参数"
                        },
                        color = Color(0x88333333),
                        fontSize = 10.sp,
                        modifier = Modifier.align(Alignment.Center)
                    )
                }
            }
        }
        Box(Modifier.fillMaxWidth().height(1.dp).background(Color(0x1FFFFFFF)))

        // left tabs + right sliders
        Row(Modifier.fillMaxSize()) {
            Column(
                Modifier
                    .width(if (compact) 64.dp else 76.dp)
                    .fillMaxHeight()
                    .background(Color(0x14000000))
                    .padding(vertical = 4.dp)
            ) {
                val tabs = listOf("笔尖", "路径", "动态", "纸纹", "湿边", "色彩", "混色", "柳叶")
                tabs.forEachIndexed { idx, name ->
                    val sel = selectedTab == idx
                    Box(
                        Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 5.dp, vertical = 3.dp)
                            .clip(RoundedCornerShape(9.dp))
                            .background(if (sel) CpColors.AccentDim else Color.Transparent)
                            .border(1.dp, if (sel) CpColors.Accent.copy(alpha = 0.5f) else Color.Transparent, RoundedCornerShape(9.dp))
                            .clickable { selectedTab = idx }
                            .padding(vertical = 8.dp),
                        contentAlignment = Alignment.Center
                    ) {
                        Text(
                            name,
                            color = if (sel) Color(0xFFCCFBF1) else CpColors.TextSecondary,
                            fontSize = 11.sp,
                            fontWeight = if (sel) FontWeight.SemiBold else FontWeight.Normal
                        )
                    }
                }
            }
            Column(
                Modifier
                    .weight(1f)
                    .fillMaxHeight()
                    .verticalScroll(rememberScrollState())
                    .padding(horizontal = 10.dp, vertical = 6.dp)
            ) {
                when (selectedTab) {
                    0 -> DabTab(
                        d = d,
                        importing = importingDab,
                        invertDab = invertDab,
                        onInvertChange = setInvertAndMaybeReimport,
                        onPickGallery = { try { dabGalleryLauncher.launch("image/*") } catch (_: Throwable) {} },
                        onPickCanvas = {
                            scope.launch {
                                val dir = File(context.cacheDir, "dab_imports").apply { mkdirs() }
                                val file = File(dir, "canvas_" + System.currentTimeMillis() + ".png")
                                val ok = withContext(Dispatchers.IO) { controller.exportPngToPath(file.absolutePath) }
                                if (ok) doImportDab(file.absolutePath)
                                else Toast.makeText(context, "无法读取当前画布", Toast.LENGTH_SHORT).show()
                            }
                        },
                        onChange = applyStudioDescriptor
                    )
                    1 -> PathTab(d, onChange = applyStudioDescriptor)
                    2 -> DynamicsTab(d, onChange = applyStudioDescriptor)
                    3 -> GrainTab(d, onChange = applyStudioDescriptor)
                    4 -> WetEdgeTab(d, onChange = applyStudioDescriptor)
                    5 -> ColorTab(d, onChange = applyStudioDescriptor)
                    6 -> BlendTab(d, onChange = applyStudioDescriptor)
                    else -> WillowTab(d, onChange = applyStudioDescriptor)
                }
            }
        }
    }
}

@Composable
private fun StudioSwitchRow(label: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, color = CpColors.TextSecondary, fontSize = 12.sp, modifier = Modifier.weight(1f))
        Switch(
            checked = checked,
            onCheckedChange = onChange,
            modifier = Modifier.scale(0.75f),
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color(0xFF04201C),
                checkedTrackColor = CpColors.Accent,
                uncheckedThumbColor = CpColors.TextSecondary,
                uncheckedTrackColor = Color(0x33FFFFFF),
                uncheckedBorderColor = Color.Transparent
            )
        )
    }
}

@Composable
private fun StudioSlider(
    label: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    valueText: String,
    onChange: (Float) -> Unit
) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 1.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, color = CpColors.TextSecondary, fontSize = 11.sp, modifier = Modifier.width(74.dp))
        Slider(
            value = value.coerceIn(range.start, range.endInclusive),
            onValueChange = onChange,
            valueRange = range,
            modifier = Modifier.weight(1f).height(34.dp),
            colors = SliderDefaults.colors(
                thumbColor = CpColors.Accent,
                activeTrackColor = CpColors.Accent,
                inactiveTrackColor = Color(0x33FFFFFF),
                activeTickColor = Color.Transparent,
                inactiveTickColor = Color.Transparent
            )
        )
        Text(
            valueText,
            color = CpColors.Accent,
            fontSize = 10.sp,
            fontWeight = FontWeight.Medium,
            textAlign = TextAlign.End,
            modifier = Modifier.width(48.dp)
        )
    }
}

@Composable
private fun StudioSection(title: String) {
    Text(
        title,
        color = CpColors.TextPrimary,
        fontSize = 11.sp,
        fontWeight = FontWeight.SemiBold,
        modifier = Modifier.padding(top = 6.dp, bottom = 2.dp)
    )
}

@Composable
private fun DabTab(
    d: BrushDescriptorUi,
    importing: Boolean,
    invertDab: Boolean,
    onInvertChange: (Boolean) -> Unit,
    onPickGallery: () -> Unit,
    onPickCanvas: () -> Unit,
    onChange: (BrushDescriptorUi) -> Unit
) {
    StudioSection("笔尖形状与纹理")
    val texLabel = when {
        d.dabTextureId == 0 -> "程序化圆形笔尖（#0）"
        d.dabTextureId >= 1000 -> "自定义 256px 笔尖（#" + d.dabTextureId + "）"
        else -> "内置纹理（#" + d.dabTextureId + "）"
    }
    Text(texLabel, color = CpColors.TextSecondary, fontSize = 11.sp, modifier = Modifier.padding(vertical = 2.dp))
    Row(
        Modifier.fillMaxWidth().padding(vertical = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        StudioSmallButton("从相册导入", enabled = !importing, onClick = onPickGallery)
        StudioSmallButton("从当前画布", enabled = !importing, onClick = onPickCanvas)
    }
    if (importing) {
        Text("正在载入并处理 256x256 笔尖…", color = CpColors.Amber, fontSize = 10.sp)
    }
    StudioSwitchRow("一键反相（白=墨，黑=透明）", invertDab, onInvertChange)
    Text(
        "默认白=墨、黑=透明；自动边缘柔化并缩放至 256×256 单通道纹理。",
        color = CpColors.TextMuted,
        fontSize = 9.sp,
        modifier = Modifier.padding(bottom = 2.dp)
    )
    StudioSlider("圆形度", d.roundness, 0.05f..1f, String.format("%.2f", d.roundness)) {
        onChange(d.copy(roundness = it))
    }
    StudioSlider("基础角度", d.baseAngleDeg, 0f..360f, d.baseAngleDeg.roundToInt().toString() + "°") {
        onChange(d.copy(baseAngleDeg = it))
    }
    StudioSwitchRow("随运笔方向旋转", d.followStrokeDir) { onChange(d.copy(followStrokeDir = it)) }
}

@Composable
private fun PathTab(d: BrushDescriptorUi, onChange: (BrushDescriptorUi) -> Unit) {
    StudioSection("路径与渐尖")
    StudioSlider("默认尺寸", d.defaultSize, 1f..300f, d.defaultSize.roundToInt().toString() + "px") {
        onChange(d.copy(defaultSize = it))
    }
    StudioSlider("间距比例", d.spacingRatio, 0.02f..2f, String.format("%.2f", d.spacingRatio)) {
        onChange(d.copy(spacingRatio = it))
    }
    StudioSlider("散布半径", d.scatterRadius, 0f..3f, String.format("%.2f", d.scatterRadius)) {
        onChange(d.copy(scatterRadius = it))
    }
    StudioSlider("粒子/步", d.countPerStep.toFloat(), 1f..16f, d.countPerStep.toString()) {
        onChange(d.copy(countPerStep = it.roundToInt().coerceIn(1, 16)))
    }
    StudioSlider("起笔渐尖", d.taperStart, 0f..1f, (d.taperStart * 100f).roundToInt().toString() + "%") {
        onChange(d.copy(taperStart = it))
    }
    StudioSlider("收笔渐尖", d.taperEnd, 0f..1f, (d.taperEnd * 100f).roundToInt().toString() + "%") {
        onChange(d.copy(taperEnd = it))
    }
}

@Composable
private fun DynamicsTab(d: BrushDescriptorUi, onChange: (BrushDescriptorUi) -> Unit) {
    StudioSection("动态映射 · 大小")
    MappingSliders(d.sizeDynamics) { onChange(d.copy(sizeDynamics = it)) }
    StudioSection("动态映射 · 不透明度")
    MappingSliders(d.opacityDynamics) { onChange(d.copy(opacityDynamics = it)) }
    StudioSection("动态映射 · 流量")
    MappingSliders(d.flowDynamics) { onChange(d.copy(flowDynamics = it)) }
    StudioSlider("角度随机抖动", d.angleJitter, 0f..360f, d.angleJitter.roundToInt().toString() + "°") {
        onChange(d.copy(angleJitter = it))
    }
}

@Composable
private fun MappingSliders(m: DynamicMappingUi, onChange: (DynamicMappingUi) -> Unit) {
    StudioSlider("压力权重", m.pressureWeight, -1f..1f, String.format("%.2f", m.pressureWeight)) {
        onChange(m.copy(pressureWeight = it))
    }
    StudioSlider("速度权重", m.speedWeight, -1f..1f, String.format("%.2f", m.speedWeight)) {
        onChange(m.copy(speedWeight = it))
    }
    StudioSlider("倾斜权重", m.tiltWeight, -1f..1f, String.format("%.2f", m.tiltWeight)) {
        onChange(m.copy(tiltWeight = it))
    }
    StudioSlider("随机抖动", m.randomJitter, 0f..1f, String.format("%.2f", m.randomJitter)) {
        onChange(m.copy(randomJitter = it))
    }
    StudioSlider("最低值", m.minValue, 0f..1f, String.format("%.2f", m.minValue)) {
        onChange(m.copy(minValue = it))
    }
}

@Composable
private fun GrainTab(d: BrushDescriptorUi, onChange: (BrushDescriptorUi) -> Unit) {
    StudioSection("纸纹交互")
    StudioSwitchRow("启用纸纹联动", d.grainEnabled) { onChange(d.copy(grainEnabled = it)) }
    StudioSlider("纸纹渗透", d.grainPenetration, 0f..1f, (d.grainPenetration * 100f).roundToInt().toString() + "%") {
        onChange(d.copy(grainPenetration = it))
    }
    Row(
        Modifier.fillMaxWidth().padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        StudioSmallButton(
            "高度裁剪",
            selected = d.grainBlendMode == 0,
            enabled = true,
            onClick = { onChange(d.copy(grainBlendMode = 0)) }
        )
        StudioSmallButton(
            "正片叠底",
            selected = d.grainBlendMode == 1,
            enabled = true,
            onClick = { onChange(d.copy(grainBlendMode = 1)) }
        )
    }
    Text(
        "高度裁剪：轻压仅擦过纸纹高点；正片叠底：颜料渗入随纸纹衰减。",
        color = CpColors.TextMuted,
        fontSize = 9.sp
    )
}

@Composable
private fun WetEdgeTab(d: BrushDescriptorUi, onChange: (BrushDescriptorUi) -> Unit) {
    StudioSection("水彩湿边")
    StudioSlider("湿边强度", d.wetEdgeStrength, 0f..1f, (d.wetEdgeStrength * 100f).roundToInt().toString() + "%") {
        onChange(d.copy(wetEdgeStrength = it))
    }
    StudioSlider("湿边宽度", d.wetEdgeWidth, 0.05f..0.40f, String.format("%.2f", d.wetEdgeWidth)) {
        onChange(d.copy(wetEdgeWidth = it))
    }
}

@Composable
private fun ColorTab(d: BrushDescriptorUi, onChange: (BrushDescriptorUi) -> Unit) {
    StudioSection("色彩抖动")
    StudioSlider("色相抖动", d.hueJitter, 0f..0.5f, String.format("%.2f", d.hueJitter)) {
        onChange(d.copy(hueJitter = it))
    }
    StudioSlider("饱和度抖动", d.saturationJitter, 0f..0.5f, String.format("%.2f", d.saturationJitter)) {
        onChange(d.copy(saturationJitter = it))
    }
    StudioSlider("明度抖动", d.brightnessJitter, 0f..0.5f, String.format("%.2f", d.brightnessJitter)) {
        onChange(d.copy(brightnessJitter = it))
    }
}

/**
 * v0.8 FR-802 混色物理 tab. The values are saved with the brush descriptor, so
 * they persist in brush_library.json and in .conibrush packs.
 */
@Composable
private fun BlendTab(d: BrushDescriptorUi, onChange: (BrushDescriptorUi) -> Unit) {
    StudioSection("颜料拾取")
    StudioSwitchRow("启用混色物理", d.blendEnabled) {
        onChange(d.copy(blendEnabled = it))
    }
    Text(
        "开启后该笔刷会先吸取画布颜料，再与前景色混合后落笔。",
        color = CpColors.TextMuted,
        fontSize = 9.sp,
        modifier = Modifier.padding(bottom = 4.dp)
    )
    StudioSlider(
        "补水率",
        d.blendResaturation,
        0f..1f,
        (d.blendResaturation * 100f).roundToInt().toString() + "%"
    ) { onChange(d.copy(blendResaturation = it)) }
    Text(
        "越高越接近前景色，越低越像清水/涂抹。",
        color = CpColors.TextMuted,
        fontSize = 9.sp
    )
    StudioSlider(
        "颜料流失",
        d.blendBleed,
        0f..1f,
        (d.blendBleed * 100f).roundToInt().toString() + "%"
    ) { onChange(d.copy(blendBleed = it)) }
    StudioSlider(
        "拖拽取样",
        d.blendPickupDrag,
        0.50f..0.99f,
        (d.blendPickupDrag * 100f).roundToInt().toString() + "%"
    ) { onChange(d.copy(blendPickupDrag = it)) }
    Text(
        "拖拽取样越高，颜料被带得越远（涂抹手指最明显）。",
        color = CpColors.TextMuted,
        fontSize = 9.sp
    )
    Spacer(Modifier.height(4.dp))
    StudioSection("取样范围")
    StudioSwitchRow("取样所有图层", d.blendSampleAllLayers) {
        onChange(d.copy(blendSampleAllLayers = it))
    }
    Text(
        "当前图层为空白时请开启此项，否则没有颜料可混（上方试画板会保持干净）。",
        color = CpColors.TextMuted,
        fontSize = 9.sp
    )
}

/**
 * v1.0.2 FR-WL02/FR-WL03 柳叶笔 (Willow Leaf / lasso fill) tab.
 * 模式 A = 手势闭合套索轮廓填充；模式 B = 压感脊线“尖-宽-尖”柳叶包络填充。
 * 参数随笔刷描述符写入 brush_library.json 与 .conibrush 包。
 */
@Composable
private fun WillowTab(d: BrushDescriptorUi, onChange: (BrushDescriptorUi) -> Unit) {
    val w = d.willow
    StudioSection("柳叶笔 / 套索填充")
    StudioSwitchRow("启用柳叶笔（闭合区域填充）", w.enabled) {
        onChange(d.copy(willow = w.copy(enabled = it)))
    }
    Text(
        if (d.isEraser) {
            "柳叶橡皮：抬起时对闭合区域执行透明擦除（Destination Out）。"
        } else {
            "落笔实时预览闭合区域；抬手时以 4×SSAA 抗锯齿一次性烘焙到当前图层（单步撤销）。"
        },
        color = CpColors.TextMuted,
        fontSize = 9.sp,
        modifier = Modifier.padding(bottom = 4.dp)
    )
    StudioSection("填充模式")
    Row(
        Modifier.fillMaxWidth().padding(vertical = 3.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        StudioSmallButton(
            "模式 A · 套索轮廓",
            selected = w.fillMode == 0,
            onClick = { onChange(d.copy(willow = w.copy(fillMode = 0))) }
        )
        StudioSmallButton(
            "模式 B · 压感柳叶",
            selected = w.fillMode == 1,
            onClick = { onChange(d.copy(willow = w.copy(fillMode = 1))) }
        )
    }
    Text(
        if (w.fillMode == 0) {
            "模式 A：沿手势轨迹自动闭合为多边形，直接填充内部。"
        } else {
            "模式 B：以手势为脊线，按压感生成“尖-宽-尖”对称/非对称柳叶包络。"
        },
        color = CpColors.TextMuted,
        fontSize = 9.sp,
        modifier = Modifier.padding(bottom = 4.dp)
    )
    StudioSection("环绕规则")
    Row(
        Modifier.fillMaxWidth().padding(vertical = 3.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        StudioSmallButton(
            "NonZero",
            selected = w.windingRule == 0,
            onClick = { onChange(d.copy(willow = w.copy(windingRule = 0))) }
        )
        StudioSmallButton(
            "EvenOdd",
            selected = w.windingRule == 1,
            onClick = { onChange(d.copy(willow = w.copy(windingRule = 1))) }
        )
    }
    StudioSection("轮廓与边缘")
    StudioSlider(
        "最大笔宽",
        w.maxWidthPx,
        1f..300f,
        w.maxWidthPx.roundToInt().toString() + "px"
    ) { onChange(d.copy(willow = w.copy(maxWidthPx = it))) }
    StudioSlider(
        "锥度锐度",
        w.taperSharpness,
        0f..1f,
        (w.taperSharpness * 100f).roundToInt().toString() + "%"
    ) { onChange(d.copy(willow = w.copy(taperSharpness = it))) }
    StudioSlider(
        "轮廓平滑",
        w.contourSmooth,
        0f..1f,
        (w.contourSmooth * 100f).roundToInt().toString() + "%"
    ) { onChange(d.copy(willow = w.copy(contourSmooth = it))) }
    StudioSlider(
        "边缘羽化",
        w.edgeFeatherPx,
        0f..20f,
        String.format("%.1fpx", w.edgeFeatherPx)
    ) { onChange(d.copy(willow = w.copy(edgeFeatherPx = it))) }
    Text(
        "边缘羽化为 0 时保持 4×SSAA 锐利抗锯齿边；抬起位移小于 3px 的轻触自动丢弃。",
        color = CpColors.TextMuted,
        fontSize = 9.sp
    )
}

/** Red → blue test board used by the 混色 tab to show carried pigment. */
private fun blendBoardColor(nx: Float): Color {
    val t = ((nx - 0.32f) / 0.36f).coerceIn(0f, 1f)
    fun mix(a: Float, b: Float) = a + (b - a) * t
    return Color(mix(0.91f, 0.18f), mix(0.27f, 0.42f), mix(0.24f, 1.0f))
}

@Composable
private fun StudioSmallButton(
    label: String,
    selected: Boolean = false,
    enabled: Boolean = true,
    onClick: () -> Unit
) {
    val bg = when {
        !enabled -> Color(0x0DFFFFFF)
        selected -> CpColors.AccentDim
        else -> Color(0x1AFFFFFF)
    }
    val fg = when {
        !enabled -> CpColors.TextMuted
        selected -> Color(0xFFCCFBF1)
        else -> CpColors.TextPrimary
    }
    Box(
        Modifier
            .clip(RoundedCornerShape(8.dp))
            .background(bg)
            .border(
                1.dp,
                if (selected) CpColors.Accent.copy(alpha = 0.6f) else Color(0x1FFFFFFF),
                RoundedCornerShape(8.dp)
            )
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp)
    ) {
        Text(label, color = fg, fontSize = 11.sp, fontWeight = FontWeight.Medium)
    }
}
