package sh.amux.android

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.core.content.ContextCompat
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import sh.amux.appcore.Act
import sh.amux.appcore.Appearance
import sh.amux.appcore.DevicesAct
import sh.amux.appcore.FleetAct
import sh.amux.appcore.FrameSize
import sh.amux.appcore.Frozen
import sh.amux.appcore.HostNews
import sh.amux.appcore.Picked
import sh.amux.appcore.Picture
import sh.amux.appcore.ReportsAct
import sh.amux.appphone.PhoneIntent
import sh.amux.core.mirror.PhoneCore
import sh.amux.core.runtime.HostId
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme
import sh.amux.design.AppearanceMode
import sh.amux.features.DrawnPages
import sh.amux.features.AttachChoice
import sh.amux.features.ComposerPlatform
import sh.amux.features.LocalCodeHighlighting
import sh.amux.features.SettingsAction
import sh.amux.features.ShownPictureDialog
import sh.amux.features.StoreFailureScreen
import sh.amux.shell.BridgeCodeHighlighting
import sh.amux.shell.PhoneLocal
import sh.amux.shell.PhoneShell
import sh.amux.shell.ShellPlatform
import sh.amux.uistate.AgentKey
import sh.amux.wire.ByteKey

/**
 * The phone app's one window: the screen its core keeps, and the system
 * screens only an activity can raise for it (pickers, the microphone's
 * permission, where a file is saved).
 */
class MainActivity : ComponentActivity(), PhoneScreen {
    private val host: PhoneHost
        get() = (application as AmuxApplication).phone

    /** A link that came before the core and an active profile were ready to take it. */
    private var waitingLink: String? by mutableStateOf(null)

    /** A tapped push notification that came before the core and an active profile were ready to take it. */
    private var waitingPush: Triple<String, String, String?>? by mutableStateOf(null)

    private var picked: ((List<Picked>) -> Unit)? = null
    private val pickPhotos = registerForActivityResult(ActivityResultContracts.PickMultipleVisualMedia()) { uris -> hand(uris) }
    private val pickFiles = registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris -> hand(uris) }

    private var saved: ((Uri?) -> Unit)? = null
    private val save = registerForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        saved?.invoke(uri)
        saved = null
    }

    private var microphone: ((Boolean) -> Unit)? = null
    private val askMicrophone = registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        microphone?.invoke(allowed)
        microphone = null
    }

    private var notify: (() -> Unit)? = null
    private val askToNotify = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        notify?.invoke()
        notify = null
    }

    internal val screenCaptureCallback = Activity.ScreenCaptureCallback { report(offer = true) }

    internal fun triggerReportOffer() = report(offer = true)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        DebugHooks.onActivityCreated(this)
        host.platform.screen = this
        drawnPages = intent.getBooleanExtra(DRAWN_PAGES, drawnPages)
        if (savedInstanceState == null) opened(intent)
        val composer = ComposerPlatform(
            pick = { choice, then ->
                picked = then
                when (choice) {
                    AttachChoice.Photo -> pickPhotos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                    AttachChoice.File -> pickFiles.launch(arrayOf("*/*"))
                }
            },
            dictationSettings = { openAppSettings() },
        )
        setContent {
            val appearance = when ((host.state as? PhoneHost.State.Running)?.core?.mirror?.shared?.pages?.appearance?.value?.wearing) {
                Appearance.LIGHT -> AppearanceMode.Light
                Appearance.DARK -> AppearanceMode.Dark
                Appearance.SYSTEM, null -> AppearanceMode.System
            }
            val dark = when (appearance) {
                AppearanceMode.Dark -> true
                AppearanceMode.Light -> false
                AppearanceMode.System -> isSystemInDarkTheme()
            }
            LaunchedEffect(dark) {
                val bars = if (dark) SystemBarStyle.dark(Color.TRANSPARENT) else SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
                enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
            }
            DebugHooks.ContentWrapper {
                AmuxTheme(appearanceMode = appearance) {
                    CompositionLocalProvider(LocalCodeHighlighting provides BridgeCodeHighlighting) {
                        when (val state = host.state) {
                            PhoneHost.State.Starting -> AmuxGround(Modifier.fillMaxSize()) {}
                            is PhoneHost.State.Failed -> StoreFailureScreen(message = state.why, onRelaunch = { host.start() })
                            is PhoneHost.State.Running -> {
                                val profile = activeProfile(state.core)
                                LaunchedEffect(state.core, profile, waitingLink, waitingPush) {
                                    waitingLink?.let { link -> pair(state.core, link) }
                                    waitingPush?.let { (h, a, t) -> openPush(state.core, h, a, t) }
                                }
                                val reading = state.core.mirror.shared.pages.agents.value?.notices?.reading
                                LaunchedEffect(reading) {
                                    if (reading != null) {
                                        val h = HostId.fromBytes(reading.agent.host)?.toString()
                                        val a = HostId.fromBytes(reading.agent.agent)?.toString()
                                        if (h != null && a != null) {
                                            PushNotificationDelivery.clearForChat(this@MainActivity, h, a)
                                        }
                                    }
                                }
                                val drawn = remember(state.core) {
                                    if (drawnPages) DrawnPages(this, state.core::page, state.core::send, state.core::host) else null
                                }
                                // Compose draws the window again for what is taken off
                                // a layer, but not for what is taken off its root: a
                                // report put away by Back stayed on screen till a touch.
                                Box(Modifier.graphicsLayer {}) {
                                    PhoneShell(
                                        mirror = state.core.mirror,
                                        send = state.core::send,
                                        blob = state.core::blob,
                                        file = state.core::file,
                                        local = PhoneLocal(appVersion = BuildConfig.VERSION_NAME),
                                        onLocal = ::local,
                                        webs = host.platform.webs,
                                        composer = composer,
                                        picture = host.platform.picked::picture,
                                        drawn = drawn,
                                        sheet = state.core.sheet,
                                    )
                                }
                            }
                        }
                        host.platform.shown?.let { shown ->
                            ShownPictureDialog(
                                name = shown.name,
                                bytes = shown.bytes,
                                file = shown.file,
                                onOpenExternally = { ShellPlatform.openOrShareFile(this, it) },
                                onShare = { ShellPlatform.shareFile(this, it) },
                                onDismiss = { host.platform.shown = null },
                            )
                        }
                    }
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        runCatching { registerScreenCaptureCallback(mainExecutor, screenCaptureCallback) }
    }

    override fun onResume() {
        super.onResume()
        host.platform.oauth.onActivityResumed()
        running()?.host(HostNews.Active(true))
    }

    override fun onPause() {
        running()?.host(HostNews.Active(false))
        super.onPause()
    }

    override fun onStop() {
        runCatching { unregisterScreenCaptureCallback(screenCaptureCallback) }
        super.onStop()
    }

    override fun onDestroy() {
        DebugHooks.onActivityDestroyed(this)
        if (host.platform.screen === this) host.platform.screen = null
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        DebugHooks.onNewIntent(this, intent)
        opened(intent)
    }

    override fun saveAs(name: String, then: (Uri?) -> Unit) {
        saved = then
        save.launch(name)
    }

    override fun askMicrophone(then: (Boolean) -> Unit) {
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            return then(true)
        }
        microphone = then
        askMicrophone.launch(Manifest.permission.RECORD_AUDIO)
    }

    override fun askToNotify(then: () -> Unit) {
        notify = then
        askToNotify.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    private fun running(): PhoneCore? = (host.state as? PhoneHost.State.Running)?.core

    private fun hand(uris: List<Uri>) {
        val then = picked ?: return
        picked = null
        then(uris.map(host.platform.picked::content))
    }

    /** A tapped notification, sign-in returning from the browser, or a pairing link. */
    private fun opened(intent: Intent?) {
        if (intent == null) return
        if (intent.getBooleanExtra(PushNotificationDelivery.EXTRA_PUSH_TAP, false)) {
            val hostId = intent.getStringExtra(PushNotificationDelivery.EXTRA_PUSH_HOST)
            val agentId = intent.getStringExtra(PushNotificationDelivery.EXTRA_PUSH_AGENT)
            val terminal = intent.getStringExtra(PushNotificationDelivery.EXTRA_PUSH_TERMINAL)
            intent.removeExtra(PushNotificationDelivery.EXTRA_PUSH_TAP)
            intent.removeExtra(PushNotificationDelivery.EXTRA_PUSH_HOST)
            intent.removeExtra(PushNotificationDelivery.EXTRA_PUSH_AGENT)
            intent.removeExtra(PushNotificationDelivery.EXTRA_PUSH_TERMINAL)
            if (hostId != null && agentId != null) {
                waitingPush = Triple(hostId, agentId, terminal)
                running()?.let { openPush(it, hostId, agentId, terminal) }
            }
            return
        }
        val uri = intent.data ?: return
        if (host.platform.oauth.handleCallbackUri(uri)) return
        val link = uri.toString()
        waitingLink = link
        running()?.let { pair(it, link) }
    }

    private fun activeProfile(core: PhoneCore): ByteKey? =
        core.mirror.shared.pages.account.value?.account?.profile
            ?: core.mirror.shared.pages.fleet.value?.profile
            ?: core.mirror.shared.pages.devices.value?.profile

    private fun openPush(core: PhoneCore, hostStr: String, agentStr: String, terminal: String?) {
        val hostId = HostId.parse(hostStr)
        val agentUuid = runCatching { UUID.fromString(agentStr.trim()) }.getOrNull()
        if (hostId == null || agentUuid == null) {
            waitingPush = null
            return
        }
        val profile = activeProfile(core) ?: return
        waitingPush = null
        val key = AgentKey(host = hostId.bytes, agent = HostId(agentUuid).bytes)
        core.send(PhoneIntent.Act(Act.Fleet(profile, FleetAct.Notice(agent = key, terminal = terminal))))
    }

    private fun pair(core: PhoneCore, link: String) {
        val profile = activeProfile(core) ?: return
        waitingLink = null
        core.send(PhoneIntent.Act(Act.Devices(profile, DevicesAct.PairByLink(link))))
    }

    /** What Settings leaves to the app. */
    private fun local(action: SettingsAction) {
        when (action) {
            SettingsAction.ReportProblem -> report(offer = false)
            SettingsAction.ContactSupport -> ShellPlatform.openExternalUrl(this, SUPPORT)
            is SettingsAction.CopyFingerprint -> ShellPlatform.copyToClipboard(this, action.fingerprint)
            else -> Unit
        }
    }

    /**
     * The screen frozen as it is, for a report: offered after a screenshot,
     * begun when the person asks for one.
     */
    private fun report(offer: Boolean) {
        val core = running() ?: return
        val captured = ReportFreezer.captureWindowBitmap(this)
        val bitmap = captured.bitmap ?: return
        val (width, height) = bitmap.width to bitmap.height
        CoroutineScope(Dispatchers.Default).launch {
            val png = ReportFreezer.encodeAndRecycleBitmap(bitmap)
            val source = host.platform.picked.picture(png)
            val frozen = Frozen(
                size = FrameSize.Points(width = width.toDouble(), height = height.toDouble(), scale = 1u),
                pictures = listOf(Picture(name = "frame.png", source = source)),
                detail = null,
                build = BuildConfig.VERSION_NAME,
                gitSha = "",
            )
            runOnUiThread {
                core.send(PhoneIntent.Act(Act.Reports(if (offer) ReportsAct.Offer(frozen) else ReportsAct.Begin(frozen))))
            }
        }
    }

    private fun openAppSettings() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
    }

    private companion object {
        /**
         * Pages are drawn by the core's own toolkit, where there are such.
         * The launch says so, for as long as the process lives.
         */
        var drawnPages = false
        const val DRAWN_PAGES = "drawn_pages"
        const val SUPPORT = "https://amux.sh/support"
    }
}
