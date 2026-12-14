package sh.amux.shell

import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.webkit.RenderProcessGoneDetail
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.RememberObserver
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import androidx.core.content.ContextCompat
import androidx.webkit.ProfileStore
import androidx.webkit.ProxyController
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.ByteArrayInputStream
import java.util.concurrent.Executor
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeoutOrNull
import sh.amux.appvalues.PreviewProblemKind
import sh.amux.core.runtime.Bridge
import sh.amux.core.runtime.HostId
import sh.amux.words.online
import sh.amux.core.runtime.ChatModel
import sh.amux.core.runtime.FileRead
import sh.amux.core.runtime.FilesOf
import sh.amux.core.runtime.RuntimeFailure
import sh.amux.core.runtime.StoreBundle
import sh.amux.core.runtime.failureDescription
import sh.amux.features.BrowserAction
import sh.amux.features.BrowserNotice
import sh.amux.features.BrowserProblem
import sh.amux.features.BrowserScreen
import sh.amux.features.BrowserScreenState
import sh.amux.uistate.AgentKey
import sh.amux.uiview.FileLink
import sh.amux.uiview.PreviewTarget
import sh.amux.uiview.TypedAddress
import sh.amux.words.hostName
import sh.amux.words.workingDirectory

/**
 * A preview of an agent's pages, pushed over its chat: a web view bound to
 * the agent's workspace, where `localhost` means the device the workspace
 * lives on. Its addresses use the workspace's name under `.localhost`,
 * which the preview's proxy carries to that device; `.html` files from the
 * chat are served from the agent's files under [PAGE_HOST].
 *
 * The route holds its own lease on the chat, which reads those files and
 * stays open under the page.
 */
@Composable
internal fun BrowserRoute(
    agent: AgentKey,
    opening: BrowserOpening,
    stores: StoreBundle,
    router: Router,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val opened = rememberChatLease(stores = stores, agent = agent)
    val model = opened?.getOrNull()?.model
    val row by stores.fleet.state.collectPart(agent) { it.row(agent) }
    val session = remember(agent, opening) {
        PreviewSession(
            context = context,
            agent = agent,
            opening = opening,
            target = stores.previewTarget(agent),
            device = row?.hostName.orEmpty(),
            stores = stores,
            scope = scope,
        )
    }
    val state by session.state.collectAsState()

    LaunchedEffect(session, model, row?.workingDirectory) {
        if (model != null) session.begin(model, row?.workingDirectory.orEmpty())
    }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        session.files.picked(it.data)
    }
    SideEffect { session.openPicker = picker::launch }
    BackHandler(enabled = state.canGoBack) { session.webView.goBack() }
    // The app's return, on the process's start, as the runtime's suspension
    // pairs with its stop.
    DisposableEffect(session) {
        val lifecycle = ProcessLifecycleOwner.get().lifecycle
        val observer = object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = session.resumed()
        }
        lifecycle.addObserver(observer)
        onDispose { lifecycle.removeObserver(observer) }
    }

    BrowserScreen(
        state = state,
        onAction = { action ->
            when (action) {
                BrowserAction.Leave -> router.pop()
                is BrowserAction.Go -> session.typed(action.typed)
                BrowserAction.GoBack -> session.webView.goBack()
                BrowserAction.GoForward -> session.webView.goForward()
                BrowserAction.Reload -> session.reload()
                BrowserAction.CopyAddress -> session.webView.url?.let { ShellPlatform.copyToClipboard(context, it) }
                BrowserAction.DismissNotice -> session.dismissNotice()
                BrowserAction.DismissReloaded -> session.dismissReloaded()
                BrowserAction.LearnMore -> ShellPlatform.openExternalUrl(context, LEARN_MORE)
            }
        },
    ) {
        key(session.webView) {
            AndroidView(
                factory = { session.webView },
                modifier = Modifier.fillMaxSize(),
            )
        }
    }
}

/** The page the notice links to, on what a preview is and why `localhost` there is the phone. */
private const val LEARN_MORE = "https://amux.sh/docs/use/previews"

/**
 * The reserved host `.html` files from the chat are served under: `.invalid`
 * never resolves, so nothing but the app answers it. An `https` host rather
 * than a scheme of the app's own, under which the web view gives relative
 * fetches and modules an opaque origin.
 */
internal const val PAGE_HOST: String = "amux-page.invalid"
internal const val PAGE_BASE: String = "https://$PAGE_HOST"

/** How long a page's file may take to arrive from the agent's device. */
private const val PAGE_READ_MS: Long = 60_000

/**
 * One open preview: its web view, its proxy on this phone's loopback, and
 * what the browser draws around them. Made when the route is, and gone
 * with it: the web view is destroyed, the process-wide proxy setting
 * cleared and the proxy closed, so one preview is live at a time.
 */
@SuppressLint("SetJavaScriptEnabled")
internal class PreviewSession(
    private val context: Context,
    private val agent: AgentKey,
    private val opening: BrowserOpening,
    private val target: PreviewTarget?,
    private val device: String,
    private val stores: StoreBundle,
    private val scope: CoroutineScope,
) : RememberObserver {
    private val _state = MutableStateFlow(
        BrowserScreenState(
            address = when (opening) {
                is BrowserOpening.Address -> target?.let { Bridge.shownAddress(opening.url, it.name) } ?: opening.url
                is BrowserOpening.Page -> opening.link.path
            },
            label = target?.label.orEmpty(),
        ),
    )
    val state: StateFlow<BrowserScreenState> = _state.asStateFlow()

    private val main: Executor = ContextCompat.getMainExecutor(context)
    private val chat = CompletableDeferred<ChatModel>()

    /** The proxy, once open: its id, and whether the web view's setting points at it yet. */
    private var preview: ULong? = null
    private var proxied = false
    private var proxyOpening = false

    /** The process's proxy setting was asked for, whether or not it holds yet. */
    private var overridden = false

    /** The address to load once the proxy is set. */
    private var owed: String? = null
    private var begun = false
    private var closed = false

    /** The wait for the device to be back, after a load that could not reach it. */
    private val retry = RetryWhenBack(
        scope = scope,
        online = stores.hosts.state.map { hosts ->
            target?.hostId?.let(HostId::fromBytes)?.let { hosts.host(it)?.online } == true
        },
        stillFailing = { !closed && _state.value.problem != null },
        reload = { reload() },
    )

    /** The notice was shown in this page load, so it is not shown again until the next. */
    private var noticed = false

    /** Why the last page file was not read, in the device's words. */
    @Volatile
    private var pageFailure: String? = null

    /** The page's file field waiting on the system's picker, which the route opens. */
    val files = PageFilePick()
    var openPicker: (Intent) -> Unit = {}

    private val profileRecord = PreviewProfiles.Preferences(context)
    private val profileName: String? = target?.workspaceId?.let { PreviewProfiles.name(stores.account.value, it) }

    /** The address the page is at, to load again in a new web view. */
    private var at: String? = null

    /** The web view the page is in: a new one once the old one's process is gone. */
    var webView: WebView by mutableStateOf(made())
        private set

    private fun made(): WebView = WebView(context).also { view ->
        // A profile per account and workspace keeps each one's cookies and
        // storage apart; it has to be set before the view is used for
        // anything. It is recorded before it is made, so no profile is made
        // that no account would prune.
        val profile = profileName
        if (profile != null && WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
            profileRecord.record(stores.account.value, profile)
            ProfileStore.getInstance().getOrCreateProfile(profile)
            WebViewCompat.setProfile(view, profile)
        }
        view.settings.javaScriptEnabled = true
        view.settings.domStorageEnabled = true
        if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
            WebViewCompat.addDocumentStartJavaScript(view, PreviewObserver.SCRIPT, setOf("*"))
        }
        if (WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            WebViewCompat.addWebMessageListener(view, PreviewObserver.CHANNEL, setOf("*")) { _, message, _, _, _ ->
                message.data?.let(::calledLoopback)
            }
        }
        view.webViewClient = Client()
        view.webChromeClient = Chrome()
    }

    // --- Starting ------------------------------------------------------------

    /** Loads what the preview was opened on, once the chat that reads its files is open. */
    suspend fun begin(model: ChatModel, folder: String) {
        if (!chat.isCompleted) chat.complete(model)
        if (begun || closed) return
        begun = true
        forgetGoneWorkspaces()
        when (opening) {
            is BrowserOpening.Address -> go(opening.url)
            is BrowserOpening.Page -> go(Bridge.pageUrl(PAGE_BASE, pagePath(opening.link, folder)))
        }
    }

    /**
     * The page's absolute path on the agent's device: its link read from
     * the agent's folder, or, where that leaves it relative (a path from
     * the home), the path the device says it is at.
     */
    private suspend fun pagePath(link: FileLink, folder: String): String {
        val joined = Bridge.filePath(folder, link.path)
        if (joined.startsWith("/") || WINDOWS_ROOT.containsMatchIn(joined)) return joined
        val files = try {
            stores.acquireFiles(FilesOf(agent))
        } catch (_: RuntimeFailure) {
            return joined
        }
        return try {
            (files.model.read(link) as? FileRead.Page)?.page?.path ?: joined
        } finally {
            files.release()
        }
    }

    /**
     * Loads [url]: a page from the agent's files at once, anything else
     * once the preview's proxy is set, opening it first if it is not.
     */
    private fun go(url: String) {
        if (closed) return
        retry.cancel()
        _state.update { it.copy(reloadedFrom = null) }
        if (Uri.parse(url).host == PAGE_HOST || proxied) {
            webView.loadUrl(url)
            return
        }
        owed = url
        if (proxyOpening) return
        val target = target
        if (target == null) {
            problem(BrowserProblem(title = null, detail = context.getString(R.string.shell_browser_no_preview)))
            return
        }
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE)) {
            problem(BrowserProblem(title = null, detail = context.getString(R.string.shell_browser_no_proxy)))
            return
        }
        proxyOpening = true
        scope.launch {
            val proxy = stores.openPreview(target.hostId).getOrElse { failure ->
                proxyOpening = false
                problem(BrowserProblem(title = null, detail = failure.failureDescription))
                return@launch
            }
            if (closed) {
                stores.closePreview(proxy.preview)
                return@launch
            }
            preview = proxy.preview
            val also = (opening as? BrowserOpening.Address)?.also
            val rules = PreviewProxyRules.rules(
                port = proxy.port.toInt(),
                also = also,
                reverseSupported = WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE_REVERSE_BYPASS),
            )
            overridden = true
            ProxyController.getInstance().setProxyOverride(PreviewProxyRules.config(rules), main) {
                if (closed) return@setProxyOverride
                proxied = true
                proxyOpening = false
                owed?.let { webView.loadUrl(it) }
                owed = null
            }
        }
    }

    /**
     * Web data this account kept for workspaces its fleet no longer
     * carries goes, once the fleet is known. Other accounts' profiles stay.
     */
    private fun forgetGoneWorkspaces() {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) return
        val workspaces = stores.previewWorkspaces() ?: return
        val profiles = ProfileStore.getInstance()
        PreviewProfiles.prune(
            account = stores.account.value,
            workspaces = workspaces.toSet(),
            inUse = profileName,
            record = profileRecord,
        ) { name ->
            // False when no profile has the name, which counts as gone; a
            // profile a web view holds throws and stays for a later prune.
            runCatching { profiles.deleteProfile(name) }.isSuccess
        }
    }

    // --- What the person does ------------------------------------------------

    /** An address typed into the field: the device's names open here, anything else in the system's browser. */
    fun typed(typed: String) {
        if (typed.isBlank()) return
        val name = target?.name
        if (name == null) {
            ShellPlatform.openExternalUrl(context, if (typed.contains("://")) typed else "http://$typed")
            return
        }
        when (val address = Bridge.typedAddress(typed, name)) {
            is TypedAddress.Preview -> go(address.url)
            is TypedAddress.Elsewhere -> ShellPlatform.openExternalUrl(context, address.url)
            null -> Unit
        }
    }

    fun reload() {
        _state.update { it.copy(problem = null) }
        val unloaded = if (proxied) at.takeIf { webView.url == null } else owed
        if (unloaded != null) go(unloaded) else webView.reload()
    }

    fun dismissNotice() {
        _state.update { it.copy(notice = null) }
    }

    fun dismissReloaded() {
        _state.update { it.copy(reloadedFrom = null) }
    }

    /**
     * The app runs again: a page whose connections the suspension cut
     * loads again, saying why, rather than sitting half-loaded.
     */
    fun resumed() {
        val preview = preview ?: return
        if (closed || webView.url == null || !stores.previewCut(preview)) return
        _state.update { it.copy(reloadedFrom = device.ifEmpty { target?.device.orEmpty() }) }
        webView.reload()
    }

    // --- What the page does --------------------------------------------------

    private fun calledLoopback(address: String) {
        if (noticed || closed) return
        noticed = true
        _state.update { it.copy(notice = BrowserNotice(address = address, device = target?.device ?: device)) }
    }

    private fun problem(problem: BrowserProblem) {
        _state.update { it.copy(problem = problem, progress = null) }
    }

    private fun shown(url: String): String {
        val uri = Uri.parse(url)
        if (uri.host == PAGE_HOST) return uri.encodedPath?.let(Bridge::pagePath) ?: url
        return target?.let { Bridge.shownAddress(url, it.name) } ?: url
    }

    private fun history(url: String?) {
        if (url != null) at = url
        _state.update {
            it.copy(
                address = url?.let(::shown) ?: it.address,
                canGoBack = webView.canGoBack(),
                canGoForward = webView.canGoForward(),
            )
        }
    }

    private inner class Client : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            if (!request.isForMainFrame) return false
            val url = request.url.toString()
            val scheme = request.url.scheme?.lowercase()
            if (scheme != "http" && scheme != "https") {
                ShellPlatform.openExternalUrl(context, url)
                return true
            }
            if (request.url.host == PAGE_HOST) return false
            val name = target?.name ?: return false
            // A top-level navigation to the device's literal names (a dev
            // server redirecting to `http://localhost:3000/`) goes to the
            // workspace's name, which the proxy carries; on the phone the
            // literal names are the phone.
            val repointed = Bridge.previewLink(url, name) ?: return false
            if (repointed == url && proxied) return false
            go(repointed)
            return true
        }

        override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
            // Only a preview opened on a file reads files: a workspace's page
            // asking for the reserved host finds nothing there, as anywhere.
            if (opening !is BrowserOpening.Page || request.url.host != PAGE_HOST) return null
            val path = request.url.encodedPath?.let(Bridge::pagePath) ?: return notFound()
            // The web view asks on a thread of its own, which waits here for
            // the file to arrive from the agent's device.
            val read = runBlocking {
                withTimeoutOrNull(PAGE_READ_MS) { chat.await().pageFile(path) }
            }
            val file = read?.getOrElse { failure ->
                pageFailure = failure.failureDescription
                null
            } ?: return notFound()
            val parts = file.mime.split(';').map { it.trim() }
            val charset = parts.drop(1).firstOrNull { it.startsWith("charset=") }?.removePrefix("charset=")
            return WebResourceResponse(
                parts.first(),
                charset,
                200,
                "OK",
                mapOf("Cache-Control" to "no-store"),
                ByteArrayInputStream(file.bytes),
            )
        }

        override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
            noticed = false
            _state.update { it.copy(problem = null, notice = null) }
            history(url)
        }

        override fun onPageFinished(view: WebView, url: String?) {
            history(url)
            if (_state.value.problem == null) retry.loaded()
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) {
            history(url)
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (!request.isForMainFrame) return
            val recorded = preview?.let(stores::previewProblem)
                ?.takeIf { it.isAbout(request.url.scheme, request.url.host, request.url.port) }
            problem(
                recorded?.let { BrowserProblem(title = it.title, detail = it.detail) }
                    ?: BrowserProblem(title = null, detail = error.description.toString()),
            )
            if (recorded?.kind == PreviewProblemKind.UNREACHABLE && !closed) retry.unreachable()
        }

        /**
         * The page's process crashed, or the system took it for memory. A
         * view whose process is gone only blocks, and leaving it unhandled
         * ends the app: a new one takes its place, and Reload loads the
         * page there.
         */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            if (!closed && view === webView) {
                webView = made()
                problem(
                    BrowserProblem(
                        title = context.getString(R.string.shell_browser_stopped),
                        detail = context.getString(R.string.shell_browser_stopped_detail),
                    ),
                )
                _state.update { it.copy(canGoBack = false, canGoForward = false) }
            }
            if (!closed) view.destroy()
            return true
        }

        override fun onReceivedHttpError(
            view: WebView,
            request: WebResourceRequest,
            errorResponse: WebResourceResponse,
        ) {
            // A dev server's own error page is the page; only a file the
            // app could not read is a failure of the preview's.
            if (!request.isForMainFrame || request.url.host != PAGE_HOST) return
            problem(
                BrowserProblem(
                    title = null,
                    detail = pageFailure ?: context.getString(R.string.shell_browser_page_unread, target?.device ?: device),
                ),
            )
        }
    }

    private inner class Chrome : WebChromeClient() {
        override fun onProgressChanged(view: WebView, newProgress: Int) {
            _state.update { it.copy(progress = if (newProgress < 100) newProgress / 100f else null) }
        }

        override fun onShowFileChooser(
            view: WebView,
            answer: ValueCallback<Array<Uri>>,
            asked: FileChooserParams,
        ): Boolean {
            files.asked(answer)
            openPicker(asked.createIntent())
            return true
        }
    }

    private fun notFound(): WebResourceResponse =
        WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), ByteArrayInputStream(ByteArray(0)))

    // --- Leaving -------------------------------------------------------------

    override fun onRemembered() = Unit

    override fun onForgotten() = close()

    override fun onAbandoned() = close()

    private fun close() {
        if (closed) return
        closed = true
        retry.cancel()
        if (overridden) {
            ProxyController.getInstance().clearProxyOverride(main) {}
        }
        preview?.let(stores::closePreview)
        preview = null
        webView.stopLoading()
        webView.destroy()
    }

    private companion object {
        val WINDOWS_ROOT = Regex("^[A-Za-z]:[\\\\/]")
    }
}
