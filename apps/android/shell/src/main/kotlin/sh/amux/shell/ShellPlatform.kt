package sh.amux.shell

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.browser.customtabs.CustomTabsIntent
import androidx.core.content.FileProvider
import java.io.BufferedOutputStream
import java.io.File
import java.io.FileOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import sh.amux.words.OpenableLink

/**
 * Android platform helpers owned by `:shell` so `:features` stays pure Compose.
 */
object ShellPlatform {
    internal const val EXPORT_RETENTION_MS: Long = 3_600_000L

    private val UNSAFE_VIEW_EXTENSIONS = setOf(
        "apk",
        "sh",
        "command",
        "bat",
        "cmd",
        "exe",
        "jar",
    )

    fun copyToClipboard(context: Context, text: String, label: String = "amux") {
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
        manager.setPrimaryClip(ClipData.newPlainText(label, text))
    }

    /** The words on the clipboard; null with none, or with something that is not words. */
    fun clipboardText(context: Context): String? {
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return null
        val clip = manager.primaryClip?.takeIf { it.itemCount > 0 } ?: return null
        return clip.getItemAt(0).coerceToText(context)?.toString()?.takeIf { it.isNotEmpty() }
    }

    fun openExternalLink(context: Context, link: OpenableLink) {
        openExternalUrl(context, link.url)
    }

    /**
     * Opens an external `http`/`https` URL in Chrome Custom Tabs (falling back
     * to `ACTION_VIEW`), or a `mailto:` URL via `ACTION_VIEW`.
     */
    fun openExternalUrl(context: Context, url: String) {
        val uri = runCatching { Uri.parse(url.trim()) }.getOrNull() ?: return
        val scheme = uri.scheme?.lowercase()
        when (scheme) {
            "http", "https" -> {
                val openedCustomTab = runCatching {
                    val customTabs = CustomTabsIntent.Builder().build()
                    if (context !is Activity) {
                        customTabs.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    }
                    customTabs.launchUrl(context, uri)
                }.isSuccess
                if (!openedCustomTab) {
                    launchViewIntent(context, uri)
                }
            }
            "mailto" -> launchViewIntent(context, uri)
        }
    }

    /**
     * Prepares a diagnostic dump file or directory for sharing via [FileProvider]
     * by pruning expired export zips and copying a single file or zipping a dump
     * bundle directory into `cacheDir/exports/`.
     */
    suspend fun prepareShareableExport(
        context: Context,
        source: File,
        nowMs: Long = System.currentTimeMillis(),
    ): File = withContext(Dispatchers.IO) {
        val exportsDir = File(context.cacheDir, "exports").apply { mkdirs() }
        pruneStaleExports(exportsDir, nowMs = nowMs)
        val baseName = source.name.ifBlank { "amux-diagnostics" }
        if (source.isDirectory) {
            val zipName = if (baseName.endsWith(".zip", ignoreCase = true)) baseName else "$baseName.zip"
            val target = File(exportsDir, zipName)
            ZipOutputStream(BufferedOutputStream(FileOutputStream(target))).use { zos ->
                val rootPath = source.canonicalFile.toPath()
                source.walkTopDown().filter { it.isFile }.forEach { entryFile ->
                    val rel = rootPath.relativize(entryFile.canonicalFile.toPath()).toString()
                        .replace(File.separatorChar, '/')
                    zos.putNextEntry(ZipEntry(rel))
                    entryFile.inputStream().use { input -> input.copyTo(zos) }
                    zos.closeEntry()
                }
            }
            target
        } else {
            val canonicalExports = exportsDir.canonicalFile
            val canonicalSource = source.canonicalFile
            if (canonicalSource.path.startsWith("${canonicalExports.path}${File.separator}")) {
                canonicalSource
            } else {
                val target = File(exportsDir, baseName)
                source.copyTo(target, overwrite = true)
                target
            }
        }
    }

    internal fun pruneStaleExports(
        exportsDir: File,
        nowMs: Long = System.currentTimeMillis(),
        retentionMs: Long = EXPORT_RETENTION_MS,
    ) {
        val cutoffMs = nowMs - retentionMs
        exportsDir.listFiles()
            ?.filter { file ->
                file.isFile &&
                    file.extension.equals("zip", ignoreCase = true) &&
                    file.lastModified() < cutoffMs
            }
            ?.forEach { it.delete() }
    }

    /**
     * Opens a downloaded local attachment in a viewer app via [FileProvider]
     * (`ACTION_VIEW` with read URI permission), falling back to [shareFile]
     * for unsafe executable extensions or when no viewer handles the MIME type.
     */
    fun openOrShareFile(context: Context, file: File) {
        val ext = file.extension.lowercase()
        if (ext in UNSAFE_VIEW_EXTENSIONS) {
            shareFile(context, file)
            return
        }
        val uri = fileProviderUri(context, file) ?: return
        val mime = resolveShareMime(file)
        val viewIntent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
        val opened = runCatching { context.startActivity(viewIntent) }.isSuccess
        if (!opened) {
            shareFile(context, file)
        }
    }

    /**
     * Shares or exports a local file via Android's system chooser using [FileProvider],
     * attaching [ClipData] and read URI permissions on both the send and chooser
     * intents and returning [Result] so callers never report false success.
     */
    fun shareFile(context: Context, file: File, mime: String = resolveShareMime(file)): Result<Unit> {
        val uri = fileProviderUri(context, file)
            ?: return Result.failure(IllegalStateException("Could not create share URI for ${file.name}"))
        val chooser = buildShareIntent(context, file, uri, mime)
        return runCatching { context.startActivity(chooser) }
    }

    /** Where in [cacheDir] a file named [name] goes to be shared, in place of the one shared before it. */
    internal fun sharedFile(cacheDir: File, name: String): File {
        val folder = File(cacheDir, "exports/file")
        folder.deleteRecursively()
        folder.mkdirs()
        return File(folder, name)
    }

    internal fun buildShareIntent(
        context: Context,
        file: File,
        uri: Uri,
        mime: String = resolveShareMime(file),
    ): Intent {
        val sendIntent = Intent(Intent.ACTION_SEND).apply {
            type = mime
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_SUBJECT, file.name)
            clipData = ClipData.newRawUri(file.name, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return Intent.createChooser(sendIntent, file.name).apply {
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
    }

    private fun fileProviderUri(context: Context, file: File): Uri? =
        runCatching {
            FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        }.getOrNull()

    private fun resolveShareMime(file: File): String {
        val ext = file.extension.lowercase()
        if (ext.isNotEmpty()) {
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.let { return it }
        }
        return "application/octet-stream"
    }

    private fun launchViewIntent(context: Context, uri: Uri) {
        val intent = Intent(Intent.ACTION_VIEW, uri).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching { context.startActivity(intent) }
    }
}
