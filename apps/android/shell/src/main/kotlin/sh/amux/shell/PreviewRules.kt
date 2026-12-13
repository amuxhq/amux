package sh.amux.shell

import sh.amux.core.runtime.FilesOf
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.webkit.ValueCallback
import androidx.webkit.ProfileStore
import androidx.webkit.ProxyConfig
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.UUID
import sh.amux.appvalues.PreviewProblem
import sh.amux.core.runtime.Bridge
import sh.amux.uistate.AgentKey
import sh.amux.uiview.FileLink
import sh.amux.uiview.PreviewTarget
import sh.amux.words.OpenableLink

/**
 * What a preview opens: an address on the workspace's device, or an
 * `.html` file the agent named, served from its files.
 */
sealed interface BrowserOpening {
    /**
     * An address the preview's proxy carries to the workspace's device.
     * [also] is a name of the developer's own (`myapp.test`) the proxy
     * carries besides the names under `.localhost`, for a link opened as a
     * preview from its menu.
     */
    data class Address(val url: String, val also: String? = null) : BrowserOpening

    /** An `.html` file the agent named, read off its device with everything it loads. */
    data class Page(val link: FileLink) : BrowserOpening
}

/**
 * Where a link or file the person taps in a chat opens: the agent's
 * preview, when the link means the agent's machine (or the file is a page),
 * or elsewhere as before.
 */
internal object PreviewEntry {
    /**
     * A chat link that names the agent's machine (`localhost`, a loopback
     * address, `0.0.0.0`, a name under `.localhost`), re-pointed onto the
     * workspace's name: opened in the preview when the agent has one.
     */
    fun forLink(
        url: String,
        target: PreviewTarget?,
        previewLink: (url: String, name: String) -> String?,
    ): BrowserOpening.Address? {
        val name = target?.name ?: return null
        return previewLink(url, name)?.let { BrowserOpening.Address(it) }
    }

    /**
     * Any other web link, opened as written from its menu: its host joins
     * the names the proxy carries to the device.
     */
    fun asPreview(link: OpenableLink): BrowserOpening.Address? {
        val scheme = link.uri.scheme?.lowercase()
        if (scheme != "http" && scheme != "https") return null
        val host = link.uri.host?.takeIf { it.isNotEmpty() } ?: return null
        val also = host.trimEnd('.').lowercase().takeUnless { it == "localhost" || it.endsWith(".localhost") }
        return BrowserOpening.Address(link.url, also)
    }

    /** A file link that names a page, which opens in the browser rather than as text. */
    fun forFile(link: FileLink, opensAsPage: (FileLink) -> Boolean): BrowserOpening.Page? =
        if (opensAsPage(link)) BrowserOpening.Page(link) else null

    /** Where a file link opens: in the browser when it names a page, else in the file viewer. */
    fun fileRoute(agent: AgentKey, link: FileLink): Route =
        forFile(link, Bridge::opensAsPage)?.let { Route.Browser(agent, it) } ?: Route.File(FilesOf(agent), link)
}

/**
 * Whether the preview's failed connection was one for the page at this
 * address, not for something else a page asked for. [port] is -1 for the
 * scheme's own, as a URI reads it.
 */
internal fun PreviewProblem.isAbout(scheme: String?, host: String?, port: Int): Boolean =
    host.equals(this.host, ignoreCase = true) &&
        (if (port != -1) port else if (scheme.equals("https", ignoreCase = true)) 443 else 80) == this.port.toInt()

/**
 * The web view's proxy settings for a preview whose SOCKS5 listener is on
 * the phone's own `127.0.0.1:port`.
 *
 * The override is process-wide, so one preview is live at a time. Every
 * name under `.localhost` goes through the proxy to the workspace's
 * device, with [also] when the preview was opened on a name of the
 * developer's own; `localhost`, `127.0.0.1` and `[::1]` stay on the phone,
 * as everything else does (a page's fonts and scripts off the web load as
 * they would anywhere, where the device would refuse them as not itself).
 *
 * Chromium's implicit rules send every loopback name direct, `.localhost`
 * included, so a plain proxy rule would carry nothing. The rules here list
 * only what the proxy carries (reverse bypass). Where the web view cannot
 * reverse its list, everything goes through the proxy but the three
 * literal names, which needs the implicit rules removed before those
 * names are added: Chromium lets a later rule override an earlier one, and
 * the implicit `<-loopback>` added last sends the literal names to the
 * proxy too. SOCKS5 rather than SOCKS4, so the device resolves the names.
 */
internal object PreviewProxyRules {
    data class Rules(
        val proxy: String,
        val bypass: List<String>,
        val reverse: Boolean,
        val removeImplicit: Boolean,
    )

    /** The literal names that mean the phone itself. */
    val LITERAL_LOOPBACK: List<String> = listOf("localhost", "127.0.0.1", "[::1]")

    fun rules(port: Int, also: String?, reverseSupported: Boolean): Rules {
        val proxy = "socks5://127.0.0.1:$port"
        return if (reverseSupported) {
            Rules(
                proxy = proxy,
                bypass = listOfNotNull("*.localhost", also),
                reverse = true,
                removeImplicit = false,
            )
        } else {
            Rules(proxy = proxy, bypass = LITERAL_LOOPBACK, reverse = false, removeImplicit = true)
        }
    }

    fun config(rules: Rules): ProxyConfig {
        val builder = ProxyConfig.Builder().addProxyRule(rules.proxy)
        // `removeImplicitRules` is the bypass rule `<-loopback>`: it has to
        // come before the literal names, or it overrides them.
        if (rules.removeImplicit) builder.removeImplicitRules()
        rules.bypass.forEach { builder.addBypassRule(it) }
        if (rules.reverse) builder.setReverseBypassEnabled(true)
        return builder.build()
    }
}

/**
 * The script a preview puts in every frame before the page's own: it
 * watches for requests to the literal loopback names, which on the phone
 * reach the phone rather than the workspace's device, and tells the app the
 * first address it sees. It only watches: every request goes as the page
 * made it.
 */
internal object PreviewObserver {
    /** The object the script posts through, as the app registers it. */
    const val CHANNEL: String = "amuxPreview"

    val SCRIPT: String = """
        (function () {
          if (window.__amuxPreviewWatching) return;
          window.__amuxPreviewWatching = true;
          var told = false;
          function loopback(raw) {
            try {
              var url = new URL(String(raw), location.href);
              var host = url.hostname.toLowerCase();
              if (host === 'localhost' || host === '[::1]' || host === '::1' || host === '0.0.0.0' || /^127\./.test(host)) {
                return url.host;
              }
            } catch (e) {}
            return null;
          }
          function tell(raw) {
            if (told || !raw) return;
            var at = loopback(raw);
            if (at && window.$CHANNEL) { told = true; window.$CHANNEL.postMessage(at); }
          }
          var fetched = window.fetch;
          if (fetched) {
            window.fetch = function (input) {
              try { tell(typeof input === 'string' ? input : (input && input.url) || input); } catch (e) {}
              return fetched.apply(this, arguments);
            };
          }
          var opened = XMLHttpRequest.prototype.open;
          XMLHttpRequest.prototype.open = function (method, url) {
            try { tell(url); } catch (e) {}
            return opened.apply(this, arguments);
          };
          // A proxy, so everything but the call it reports (constants,
          // subclasses, the wrong number of arguments) is the page's own
          // business with the original.
          function watched(Original) {
            if (!Original) return Original;
            return new Proxy(Original, {
              construct: function (target, args, made) {
                try { tell(args[0]); } catch (e) {}
                return Reflect.construct(target, args, made);
              }
            });
          }
          window.WebSocket = watched(window.WebSocket);
          window.EventSource = watched(window.EventSource);
          window.addEventListener('error', function (event) {
            var target = event.target;
            if (target && target !== window) { tell(target.src || target.href); }
          }, true);
        })();
    """.trimIndent()
}

/**
 * A page's file field, while the system's picker is open for it. The web
 * view opens no other until it is answered, so it always is: with the
 * files picked, or with null when there were none.
 */
internal class PageFilePick {
    private var answer: ValueCallback<Array<Uri>>? = null

    fun asked(answer: ValueCallback<Array<Uri>>) {
        picked(null)
        this.answer = answer
    }

    /**
     * [result] is the picker's, null where it was left. Several files come
     * as its clip, which `FileChooserParams.parseResult` does not read.
     */
    fun picked(result: Intent?) {
        val answer = answer ?: return
        this.answer = null
        val files = result?.clipData?.let { clip -> List(clip.itemCount) { clip.getItemAt(it).uri } }
            ?: listOfNotNull(result?.data)
        answer.onReceiveValue(files.toTypedArray().takeIf { it.isNotEmpty() })
    }
}

/**
 * The web data each account's previews keep: a WebView profile per
 * account and workspace, so one workspace previewed from two accounts on
 * this phone keeps two sets of cookies and storage. WebView's profiles are
 * one list for the whole app, so each account records the names it made,
 * and pruning removes only what the account pruning recorded: a profile
 * no account recorded, or another account did, is never touched.
 */
object PreviewProfiles {
    /**
     * The profile [account] keeps for [workspace]: a UUID from the SHA-256
     * of both, stable across launches and valid as a profile's name.
     */
    internal fun name(account: String, workspace: String): String {
        val digest = MessageDigest.getInstance("SHA-256")
            .digest("amux-preview\u0000$account\u0000$workspace".toByteArray(Charsets.UTF_8))
        // Version 8 (a custom UUID) in the variant RFC 9562 defines.
        digest[6] = ((digest[6].toInt() and 0x0f) or 0x80).toByte()
        digest[8] = ((digest[8].toInt() and 0x3f) or 0x80).toByte()
        val bytes = ByteBuffer.wrap(digest, 0, 16)
        return UUID(bytes.long, bytes.long).toString()
    }

    /** Where each account's made profile names are kept. */
    internal interface Record {
        fun recorded(account: String): Set<String>
        fun record(account: String, name: String)
        fun forget(account: String, names: Set<String>)
    }

    /**
     * Removes the profiles [account] recorded for workspaces not among
     * [workspaces], its own, except [inUse], and forgets those removed.
     * [delete] answers whether the profile is gone (or never was); one
     * WebView still holds stays recorded for a later prune.
     */
    internal fun prune(
        account: String,
        workspaces: Set<String>,
        inUse: String?,
        record: Record,
        delete: (String) -> Boolean,
    ) {
        val kept = workspaces.mapTo(mutableSetOf()) { name(account, it) }
        val gone = record.recorded(account)
            .filter { it !in kept && it != inUse }
            .filterTo(mutableSetOf()) { delete(it) }
        if (gone.isNotEmpty()) record.forget(account, gone)
    }

    /** Removes every profile [account] recorded, with the account itself. */
    fun forgetAccount(context: Context, account: String) {
        val record = Preferences(context)
        if (record.recorded(account).isEmpty()) return
        prune(account = account, workspaces = emptySet(), inUse = null, record = record) { name ->
            runCatching { ProfileStore.getInstance().deleteProfile(name) }.isSuccess
        }
    }

    /** Each account's names in the app's preferences, one string set per account. */
    internal class Preferences(context: Context) : Record {
        private val prefs = context.getSharedPreferences("preview-profiles", Context.MODE_PRIVATE)

        override fun recorded(account: String): Set<String> = prefs.getStringSet(account, null).orEmpty().toSet()

        override fun record(account: String, name: String) {
            val names = recorded(account)
            if (name !in names) prefs.edit().putStringSet(account, names + name).commit()
        }

        override fun forget(account: String, names: Set<String>) {
            prefs.edit().putStringSet(account, recorded(account) - names).commit()
        }
    }
}
