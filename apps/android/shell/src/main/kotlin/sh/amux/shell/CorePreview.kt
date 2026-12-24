package sh.amux.shell

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.View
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.webkit.ProfileStore
import androidx.webkit.ProxyController
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import java.io.ByteArrayInputStream
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import sh.amux.appcore.Act
import sh.amux.appcore.ChatId
import sh.amux.appcore.Offer
import sh.amux.appcore.PageFile
import sh.amux.appcore.PageGo
import sh.amux.appcore.PageKind
import sh.amux.appcore.PageProblem
import sh.amux.appcore.PageTo
import sh.amux.appcore.PageView
import sh.amux.appcore.PreviewsAct
import sh.amux.bridge.WebStands
import sh.amux.bridge.pageMayGo
import sh.amux.bridge.pagePath
import sh.amux.bridge.pageUrl
import sh.amux.core.mirror.ChatMirror
import sh.amux.features.BrowserAction
import sh.amux.features.BrowserNotice
import sh.amux.features.BrowserProblem
import sh.amux.features.BrowserScreen
import sh.amux.features.BrowserScreenState
import sh.amux.features.DrawnWeb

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

/** The page the notice links to, on what a preview is and why `localhost` there is the phone. */
private const val LEARN_MORE = "https://amux.sh/docs/use/previews"

/**
 * The web views of every chat's pages, each kept while its page is in the
 * core's list so a page covered by another keeps where it was. The proxy
 * setting is one for the whole process, so it names the proxy of the page
 * last brought up.
 */
@Stable
class PageWebs(private val context: Context) {
    /** Tells the core; set by the shell, called on the main thread. */
    var act: (Act) -> Unit = {}

    private val webs = mutableMapOf<Pair<ChatId, ULong>, PageWeb>()
    private val main = Handler(Looper.getMainLooper())
    private val requests = AtomicLong(0)
    private val waiting = java.util.concurrent.ConcurrentHashMap<ULong, CompletableFuture<PageFile>>()
    private val profiles = PreviewProfiles.Preferences(context)

    /** What the process's proxy setting names, once it holds. */
    private var proxied: Pair<Int, List<String>>? = null

    internal fun of(chat: ChatId, page: PageView): PageWeb = webs.getOrPut(chat to page.id) { PageWeb(chat, page) }

    /** Lets go of the web views of pages no longer in any chat's list. */
    fun keep(pages: Set<Pair<ChatId, ULong>>) {
        val gone = webs.keys - pages
        gone.forEach { webs.remove(it)?.destroy() }
        if (gone.isNotEmpty() && webs.isEmpty() && proxied != null) {
            proxied = null
            ProxyController.getInstance().clearProxyOverride(ContextCompat.getMainExecutor(context)) {}
        }
    }

    /** The core's answer to a page's request for a file of the agent's device. */
    fun answer(request: ULong, answer: PageFile) {
        waiting.remove(request)?.complete(answer)
    }

    /**
     * Previews' web data is kept for these workspaces of the profile's and
     * no others. Other profiles' web data stays.
     */
    fun keepData(profile: String, workspaces: List<String>) {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) return
        val store = ProfileStore.getInstance()
        val inUse = webs.values.mapNotNull { it.profile }.toSet()
        PreviewProfiles.prune(account = profile, workspaces = workspaces.toSet(), inUse = null, record = profiles) { name ->
            // A profile a web view holds throws, and stays for a later prune.
            name !in inUse && runCatching { store.deleteProfile(name) }.isSuccess
        }
    }

    /** Points the process's proxy setting at `port`, then runs [then]. */
    private fun proxy(port: Int, names: List<String>, then: () -> Unit) {
        if (proxied == port to names) return then()
        val rules = PreviewProxyRules.rules(
            port = port,
            also = names,
            reverseSupported = WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE_REVERSE_BYPASS),
        )
        ProxyController.getInstance().setProxyOverride(PreviewProxyRules.config(rules), ContextCompat.getMainExecutor(context)) {
            proxied = port to names
            then()
        }
    }

    /** One page's web view, made again when its process goes. */
    @SuppressLint("SetJavaScriptEnabled")
    internal inner class PageWeb(private val chat: ChatId, first: PageView) {
        private val id = first.id
        private val file = first.kind is PageKind.File

        /** A profile per account and workspace keeps each one's cookies and storage apart. */
        val profile: String? = (first.kind as? PageKind.Preview)?.let { PreviewProfiles.name(chat.profile.toString(), it.workspaceId) }

        var view: WebView by mutableStateOf(made())
            private set
        var progress: Float? by mutableStateOf(null)
            private set
        var canGoBack: Boolean by mutableStateOf(false)
            private set
        var canGoForward: Boolean by mutableStateOf(false)
            private set

        /** The page's file field waiting on the system's picker, which the page opens. */
        val files = PageFilePick()
        var openPicker: (android.content.Intent) -> Unit = {}

        /** The number of the last place the core sent it to that it went. */
        private var went: ULong = 0u

        private fun tell(act: PreviewsAct) = act(Act.Previews(chat, act))

        private fun made(): WebView = WebView(context).also { view ->
            // Set before the view is used for anything; recorded before it is
            // made, so no profile is made that no account would prune.
            if (profile != null && WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)) {
                profiles.record(chat.profile.toString(), profile)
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
                    message.data?.let { tell(PreviewsAct.Called(id, it)) }
                }
            }
            view.webViewClient = Client()
            view.webChromeClient = Chrome()
        }

        /** Goes where the core says, once for each number; a preview once its proxy is set. */
        fun follow(go: PageGo?, kind: PageKind) {
            if (go == null || go.number <= went) return
            val preview = kind as? PageKind.Preview
            val port = preview?.port
            if (preview != null && port == null) return
            went = go.number
            val load = {
                when (val to = go.to) {
                    is PageTo.Address -> view.loadUrl(to.v1)
                    is PageTo.File -> view.loadUrl(pageUrl(PAGE_BASE, to.v1))
                    PageTo.Again -> view.reload()
                }
            }
            when {
                preview == null -> load()
                !WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE) -> {
                    val why = context.getString(R.string.shell_browser_no_proxy)
                    tell(PreviewsAct.NotLoaded(id, null, sh.amux.appcore.NotLoaded.Failed(why)))
                }
                else -> proxy(port!!.toInt(), preview.names, load)
            }
        }

        fun destroy() {
            view.stopLoading()
            view.destroy()
        }

        private fun history() {
            canGoBack = view.canGoBack()
            canGoForward = view.canGoForward()
        }

        private inner class Client : WebViewClient() {
            // Chromium calls onPageFinished for its built-in error page right
            // after onReceivedError; ignore that finished callback so the core
            // keeps the failure and its retry timer alive.
            private var failed = false

            override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
                if (!request.isForMainFrame || request.url.host == PAGE_HOST) return false
                val url = request.url.toString()
                if (pageMayGo(url)) return false
                tell(PreviewsAct.Went(id, url, post = request.method.equals("POST", ignoreCase = true)))
                return true
            }

            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
                // Only a page opened on a file reads files: a workspace's page
                // asking for the reserved host finds nothing there, as anywhere.
                if (!file || request.url.host != PAGE_HOST) return null
                val path = request.url.encodedPath?.let(::pagePath) ?: return notFound()
                val number = requests.incrementAndGet().toULong()
                val answer = CompletableFuture<PageFile>()
                waiting[number] = answer
                main.post { tell(PreviewsAct.Read(id, number, path)) }
                // The web view asks on a thread of its own, which waits here
                // for the file to arrive from the agent's device.
                val read = runCatching { answer.get(PAGE_READ_MS, TimeUnit.MILLISECONDS) }.getOrNull()
                waiting.remove(number)
                val file = read as? PageFile.Read ?: return notFound()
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
                failed = false
                tell(PreviewsAct.Started(id))
                history()
            }

            override fun onPageFinished(view: WebView, url: String?) {
                if (!failed) tell(PreviewsAct.Loaded(id))
                history()
            }

            override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) {
                url?.let { tell(PreviewsAct.At(id, it)) }
                history()
            }

            override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
                if (!request.isForMainFrame) return
                failed = true
                val said = error.description.toString()
                // Another load took its place, or the person stopped it.
                val why = if ("ERR_ABORTED" in said) {
                    sh.amux.appcore.NotLoaded.GivenUp
                } else {
                    sh.amux.appcore.NotLoaded.Failed(said)
                }
                tell(PreviewsAct.NotLoaded(id, request.url.toString(), why))
            }

            /**
             * The page's process crashed, or the system took it for memory. A
             * view whose process is gone only blocks, and leaving it unhandled
             * ends the app: a new one takes its place for Reload to load in.
             */
            override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
                if (view === this@PageWeb.view) {
                    this@PageWeb.view = made()
                    canGoBack = false
                    canGoForward = false
                    tell(PreviewsAct.Stopped(id))
                }
                view.destroy()
                return true
            }
        }

        private inner class Chrome : WebChromeClient() {
            override fun onProgressChanged(view: WebView, newProgress: Int) {
                progress = if (newProgress < 100) newProgress / 100f else null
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
    }
}

private fun notFound(): WebResourceResponse =
    WebResourceResponse("text/plain", "utf-8", 404, "Not Found", emptyMap(), ByteArrayInputStream(ByteArray(0)))

/** The web view of a page as a drawn page stands it, with the [page] as the core last had it. */
internal class HostedWeb(private val web: PageWebs.PageWeb, private val page: PageView) : DrawnWeb {
    override val view: View get() = web.view

    override val stands get() = WebStands(back = web.canGoBack, forward = web.canGoForward, loading = web.progress)

    override fun turns(forward: Boolean) = if (forward) web.view.goForward() else web.view.goBack()

    @Composable
    override fun Here(live: Boolean) {
        LaunchedEffect(web, page.go, page.kind) { web.follow(page.go, page.kind) }
        val picker = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
            web.files.picked(it.data)
        }
        SideEffect { web.openPicker = picker::launch }
        BackHandler(enabled = live && web.canGoBack) { web.view.goBack() }
    }
}

/** One of a chat's pages, on a page over it, as the core shows it. */
@Composable
internal fun CorePage(
    chat: ChatMirror,
    id: ChatId,
    page: ULong,
    webs: PageWebs,
    press: (Offer) -> Unit,
    back: () -> Unit,
) {
    val context = LocalContext.current
    val shown = chat.previews.value?.pages?.firstOrNull { it.id == page } ?: return
    val web = webs.of(id, shown)
    LaunchedEffect(web, shown.go, shown.kind) { web.follow(shown.go, shown.kind) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
        web.files.picked(it.data)
    }
    SideEffect { web.openPicker = picker::launch }
    BackHandler(enabled = web.canGoBack) { web.view.goBack() }
    val device = when (val kind = shown.kind) {
        is PageKind.Preview -> kind.device
        is PageKind.File -> chat.agent.value?.card?.host.orEmpty()
    }
    BrowserScreen(
        state = BrowserScreenState(
            address = shown.address,
            label = (shown.kind as? PageKind.Preview)?.label.orEmpty(),
            progress = web.progress,
            canGoBack = web.canGoBack,
            canGoForward = web.canGoForward,
            problem = shown.failure?.let { problem(it, device) },
            notice = shown.notice?.let { BrowserNotice(address = it, device = device) },
            reloadedFrom = device.takeIf { shown.reloaded },
        ),
        onAction = { action ->
            when (action) {
                BrowserAction.Leave -> back()
                is BrowserAction.Go -> webs.act(Act.Previews(id, PreviewsAct.Go(page, action.typed)))
                BrowserAction.GoBack -> web.view.goBack()
                BrowserAction.GoForward -> web.view.goForward()
                BrowserAction.Reload -> press(shown.reload)
                BrowserAction.CopyAddress -> press(shown.copyAddress)
                BrowserAction.DismissNotice, BrowserAction.DismissReloaded -> press(shown.dismiss)
                BrowserAction.LearnMore -> ShellPlatform.openExternalUrl(context, LEARN_MORE)
            }
        },
    ) {
        key(web.view) {
            AndroidView(factory = { web.view }, modifier = Modifier.fillMaxSize())
        }
    }
}

/** Why a page shows nothing, naming the device. */
@Composable
private fun problem(why: PageProblem, device: String): BrowserProblem = when (why) {
    is PageProblem.NothingListening -> BrowserProblem(
        stringResource(R.string.shell_page_nothing_listening, why.port.toInt()),
        stringResource(R.string.shell_page_nothing_listening_detail, device, why.port.toInt()),
    )
    PageProblem.PlanLapsed -> BrowserProblem(
        stringResource(R.string.shell_page_plan_lapsed, device),
        stringResource(R.string.shell_page_plan_lapsed_detail, device),
    )
    is PageProblem.NotTheDevice -> BrowserProblem(
        stringResource(R.string.shell_page_not_the_device, why.address, device),
        stringResource(R.string.shell_page_not_the_device_detail, device),
    )
    PageProblem.Unreachable -> BrowserProblem(
        stringResource(R.string.shell_page_unreachable, device),
        stringResource(R.string.shell_page_unreachable_detail, device),
    )
    is PageProblem.Refused -> BrowserProblem(stringResource(R.string.shell_page_refused, why.address), why.said)
    is PageProblem.NotLoaded -> BrowserProblem(null, why.said)
    PageProblem.Stopped -> BrowserProblem(
        stringResource(R.string.shell_browser_stopped),
        stringResource(R.string.shell_browser_stopped_detail),
    )
    is PageProblem.NoProxy -> BrowserProblem(null, why.said)
}
