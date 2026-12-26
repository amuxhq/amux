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
import java.io.File

/**
 * Android platform helpers owned by `:shell` so `:features` stays pure Compose.
 */
object ShellPlatform {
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

    /** The words on the clipboard, where it holds any and the app is in front. */
    fun copiedText(context: Context): String? {
        val manager = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return null
        val clip = manager.primaryClip?.takeIf { it.itemCount > 0 } ?: return null
        return clip.getItemAt(0).text?.toString()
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
