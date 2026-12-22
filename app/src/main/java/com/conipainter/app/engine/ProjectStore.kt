package com.conipainter.app.engine

import android.content.Context
import org.json.JSONObject
import java.io.File
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock

data class ProjectEntry(
    val path: String,
    val name: String,
    val width: Int,
    val height: Int,
    val dpi: Int,
    val layerCount: Int,
    val modifiedAt: Long,
    val sizeBytes: Long,
    val stabilizerLevel: Float
)

/**
 * v0.2 gallery storage. Project files live in filesDir/projects/<id>.coniproj;
 * the name, size, layer count and DPI come from the small metadata block in
 * the file header, the cover from the embedded 256px JPEG, so listing never
 * decompresses a whole canvas.
 */
object ProjectStore {
    private const val SESSION_PREFS = "coni_session"
    private const val KEY_OPEN_PATH = "open_project_path"

    /** Serializes engine lifecycle calls (open/close/create) off the UI thread. */
    private val engineLock = ReentrantLock()

    fun projectsDir(context: Context): File =
        File(context.filesDir, "projects").apply { mkdirs() }

    @Volatile
    private var migrationChecked = false

    /** One-time non-destructive import of the v0.1 autosave canvas. */
    fun migrateLegacy(context: Context): String? = try {
        ConiPainterJNI.nativeMigrateLegacyAutosave(context.filesDir.absolutePath)
    } catch (_: Throwable) {
        null
    }

    fun ensureMigrated(context: Context) {
        if (migrationChecked) return
        migrationChecked = true
        migrateLegacy(context)
    }

    fun list(context: Context): List<ProjectEntry> {
        ensureMigrated(context)
        val dir = projectsDir(context)
        val files = dir.listFiles { f -> f.isFile && f.name.endsWith(".coniproj") }
            ?: return emptyList()
        val out = ArrayList<ProjectEntry>(files.size)
        for (file in files) {
            val meta = readMeta(file.absolutePath) ?: continue
            out.add(
                ProjectEntry(
                    path = file.absolutePath,
                    name = meta.optString("name", file.nameWithoutExtension),
                    width = meta.optInt("width", 0),
                    height = meta.optInt("height", 0),
                    dpi = meta.optInt("dpi", 72),
                    layerCount = meta.optInt("layerCount", 0),
                    modifiedAt = meta.optLong("modifiedAt", file.lastModified()),
                    sizeBytes = file.length(),
                    stabilizerLevel = meta.optDouble("stabilizerLevel", 0.0).toFloat()
                )
            )
        }
        out.sortByDescending { it.modifiedAt }
        return out
    }

    fun readMeta(path: String): JSONObject? = try {
        ConiPainterJNI.nativeReadProjectMeta(path)?.let { JSONObject(it) }
    } catch (_: Throwable) {
        null
    }

    fun thumbnail(path: String): ByteArray? = try {
        ConiPainterJNI.nativeExtractThumbnailJpeg(path)
    } catch (_: Throwable) {
        null
    }

    fun newPath(context: Context): String =
        ConiPainterJNI.nativeNewProjectPath()
            ?: File(projectsDir(context), "${System.currentTimeMillis()}.coniproj").absolutePath

    fun create(
        context: Context,
        width: Int,
        height: Int,
        dpi: Int,
        bgColor: Int,
        name: String
    ): String? = engineLock.withLock {
        val path = newPath(context)
        val ok = ConiPainterJNI.nativeCreateNewCanvas(width, height, dpi, bgColor, path, name)
        if (ok) {
            setSessionPath(context, path)
            path
        } else {
            null
        }
    }

    fun open(context: Context, path: String): Boolean = engineLock.withLock {
        if (!File(path).isFile) return false
        val ok = ConiPainterJNI.nativeOpenProject(path)
        if (ok) setSessionPath(context, path)
        ok
    }

    fun close(context: Context) = engineLock.withLock {
        ConiPainterJNI.nativeCloseProject()
        clearSession(context)
    }

    fun rename(path: String, name: String): Boolean =
        ConiPainterJNI.nativeRenameProject(path, name)

    fun duplicate(context: Context, path: String, name: String): String? {
        val dst = newPath(context)
        return if (ConiPainterJNI.nativeDuplicateProject(path, dst, name)) dst else null
    }

    fun delete(path: String): Boolean = File(path).delete()

    fun exportPng(projectPath: String, outputPath: String): Boolean =
        ConiPainterJNI.nativeExportProjectPng(projectPath, outputPath)

    fun exportPsd(projectPath: String, outputPath: String): Boolean =
        ConiPainterJNI.nativeExportProjectPsd(projectPath, outputPath)

    /** Imports a PSD file into a new .coniproj project and returns its path. */
    fun importPsd(context: Context, psdPath: String, name: String): String? {
        val path = newPath(context)
        return if (ConiPainterJNI.nativeImportPsdToProject(psdPath, path, name)) path else null
    }

    // ------------------------------------------------------------ session

    private fun prefs(context: Context) =
        context.getSharedPreferences(SESSION_PREFS, Context.MODE_PRIVATE)

    fun setSessionPath(context: Context, path: String) {
        prefs(context).edit().putString(KEY_OPEN_PATH, path).apply()
    }

    /** Path of a canvas that was open when the process died, if still valid. */
    fun sessionPath(context: Context): String? {
        val path = prefs(context).getString(KEY_OPEN_PATH, null) ?: return null
        return path.takeIf { File(it).isFile }
    }

    fun clearSession(context: Context) {
        prefs(context).edit().remove(KEY_OPEN_PATH).apply()
    }

    // ------------------------------------------------------------ memory

    /** Rough peak footprint: composite buffer + one paint layer + undo tiles. */
    fun estimateMemoryBytes(width: Int, height: Int): Long =
        width.toLong() * height.toLong() * 4L * 3L / 2L + 16L * 1024L * 1024L

    fun safeBudgetBytes(): Long = (Runtime.getRuntime().maxMemory() * 0.45).toLong()

    fun memoryLabel(bytes: Long): String = when {
        bytes >= 1024L * 1024L * 1024L -> String.format("%.1f GB", bytes / (1024.0 * 1024.0 * 1024.0))
        else -> "${bytes / (1024L * 1024L)} MB"
    }
}