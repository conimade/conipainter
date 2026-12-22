package com.conipainter.app.engine

import android.content.ContentValues
import android.content.Context
import android.os.Environment
import android.provider.MediaStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Exports a composited canvas to the system gallery:
 * Rust encodes a lossless PNG into the app cache, then the Kotlin layer copies
 * it into MediaStore (Pictures/ConiPainter) so no storage permission is needed
 * on Android 10+.
 */
object GalleryExport {
    const val MIN_FREE_BYTES = 20L * 1024L * 1024L

    /** Exports the currently open canvas through the engine. */
    suspend fun exportPng(context: Context, controller: EngineController): String? =
        withContext(Dispatchers.IO) {
            val tmp = File(context.cacheDir, "coni_export_${System.currentTimeMillis()}.png")
            try {
                val ok = ConiPainterJNI.nativeExportPng(tmp.absolutePath)
                if (!ok) return@withContext null
                publishPng(context, tmp)
            } catch (e: Exception) {
                "导出失败：${e.message ?: "未知错误"}"
            } finally {
                tmp.delete()
            }
        }

    /** Exports a gallery project without opening it in the engine. */
    suspend fun exportProject(context: Context, projectPath: String): String? =
        withContext(Dispatchers.IO) {
            val tmp = File(context.cacheDir, "coni_export_${System.currentTimeMillis()}.png")
            try {
                val ok = ProjectStore.exportPng(projectPath, tmp.absolutePath)
                if (!ok) return@withContext "导出失败：工程读取异常"
                publishPng(context, tmp)
            } catch (e: Exception) {
                "导出失败：${e.message ?: "未知错误"}"
            } finally {
                tmp.delete()
            }
        }

    /** Exports the currently open canvas as a layered PSD through the engine. */
    suspend fun exportPsd(context: Context, controller: EngineController): String? =
        withContext(Dispatchers.IO) {
            val tmp = File(context.cacheDir, "coni_export_${System.currentTimeMillis()}.psd")
            try {
                val ok = ConiPainterJNI.nativeExportPsd(tmp.absolutePath)
                if (!ok) return@withContext "导出 PSD 失败"
                publishPsd(context, tmp)
            } catch (e: Exception) {
                "导出 PSD 失败：${e.message ?: "未知错误"}"
            } finally {
                tmp.delete()
            }
        }

    /** Exports a saved gallery project as a layered PSD without opening it. */
    suspend fun exportProjectPsd(context: Context, projectPath: String): String? =
        withContext(Dispatchers.IO) {
            val tmp = File(context.cacheDir, "coni_export_${System.currentTimeMillis()}.psd")
            try {
                val ok = ProjectStore.exportPsd(projectPath, tmp.absolutePath)
                if (!ok) return@withContext "导出 PSD 失败：工程读取异常"
                publishPsd(context, tmp)
            } catch (e: Exception) {
                "导出 PSD 失败：${e.message ?: "未知错误"}"
            } finally {
                tmp.delete()
            }
        }

    private fun publishPsd(context: Context, tmp: File): String {
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, "ConiPainter_$stamp.psd")
            put(MediaStore.MediaColumns.MIME_TYPE, "image/vnd.adobe.photoshop")
            put(
                MediaStore.MediaColumns.RELATIVE_PATH,
                Environment.DIRECTORY_DOWNLOADS + File.separator + "ConiPainter"
            )
            put(MediaStore.MediaColumns.IS_PENDING, 1)
        }
        val resolver = context.contentResolver
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: return "导出 PSD 失败：无法在下载目录创建文件"
        try {
            val wrote = resolver.openOutputStream(uri)?.use { out ->
                tmp.inputStream().use { input -> input.copyTo(out) }
                true
            } ?: false
            if (!wrote) throw IOException("无法写入下载目录")
            val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
            resolver.update(uri, done, null, null)
        } catch (e: Exception) {
            runCatching { resolver.delete(uri, null, null) }
            return "导出 PSD 失败：${e.message ?: "写入下载目录异常"}"
        }
        return "已导出 PSD 到下载目录 Download/ConiPainter"
    }

    private fun publishPng(context: Context, tmp: File): String {
        val stamp = SimpleDateFormat("yyyyMMdd_HHmmss", Locale.US).format(Date())
        val values = ContentValues().apply {
            put(MediaStore.Images.Media.DISPLAY_NAME, "ConiPainter_$stamp.png")
            put(MediaStore.Images.Media.MIME_TYPE, "image/png")
            put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + File.separator + "ConiPainter")
            put(MediaStore.Images.Media.IS_PENDING, 1)
        }
        val resolver = context.contentResolver
        val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)
            ?: return "导出失败：无法在相册中创建文件"
        try {
            val wrote = resolver.openOutputStream(uri)?.use { out ->
                tmp.inputStream().use { input -> input.copyTo(out) }
                true
            } ?: false
            if (!wrote) throw IOException("无法写入相册")
            val done = ContentValues().apply { put(MediaStore.Images.Media.IS_PENDING, 0) }
            resolver.update(uri, done, null, null)
        } catch (e: Exception) {
            runCatching { resolver.delete(uri, null, null) }
            return "导出失败：${e.message ?: "写入相册异常"}"
        }
        return "已导出 PNG 到相册 Pictures/ConiPainter"
    }
}