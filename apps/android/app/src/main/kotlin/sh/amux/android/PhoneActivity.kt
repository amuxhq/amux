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
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.core.content.ContextCompat
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import sh.amux.appcore.Act
import sh.amux.appcore.DevicesAct
import sh.amux.appcore.FrameSize
import sh.amux.appcore.Frozen
import sh.amux.appcore.HostNews
import sh.amux.appcore.Picked
import sh.amux.appcore.Picture
import sh.amux.appcore.ReportsAct
import sh.amux.appphone.PhoneIntent
import sh.amux.core.mirror.PhoneCore
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme
import sh.amux.design.AppearanceMode
import sh.amux.features.AttachChoice
import sh.amux.features.ComposerPlatform
import sh.amux.features.LocalCodeHighlighting
import sh.amux.features.SettingsAction
import sh.amux.features.SettingsAppearance
import sh.amux.features.ShownPictureDialog
import sh.amux.features.StoreFailureScreen
import sh.amux.shell.BridgeCodeHighlighting
import sh.amux.shell.PhoneLocal
import sh.amux.shell.PhoneShell
import sh.amux.shell.ShellPlatform

/**
 * The phone app's one window: the screen its core keeps, and the system
 * screens only an activity can raise for it (pickers, the microphone's
 * permission, where a file is saved).
 */
class PhoneActivity : ComponentActivity(), PhoneScreen {
    private val host: PhoneHost
        get() = (application as AmuxApplication).phone!!

    /** A link that came before the core was there to take it. */
    private var waitingLink: String? = null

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

    private val screenCaptured = Activity.ScreenCaptureCallback { report(offer = true) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        host.platform.screen = this
        DebugHooks.onPhoneActivityCreated(this)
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
            val dark = when (host.appearance) {
                AppearanceMode.Dark -> true
                AppearanceMode.Light -> false
                AppearanceMode.System -> isSystemInDarkTheme()
            }
            LaunchedEffect(dark) {
                val bars = if (dark) SystemBarStyle.dark(Color.TRANSPARENT) else SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
                enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
            }
            DebugHooks.ContentWrapper {
            AmuxTheme(appearanceMode = host.appearance) {
                CompositionLocalProvider(LocalCodeHighlighting provides BridgeCodeHighlighting) {
                    when (val state = host.state) {
                        PhoneHost.State.Starting -> AmuxGround(Modifier.fillMaxSize()) {}
                        is PhoneHost.State.Failed -> StoreFailureScreen(message = state.why, onRelaunch = { host.start() })
                        is PhoneHost.State.Running -> {
                            LaunchedEffect(state.core) { waitingLink?.let { link -> pair(state.core, link) } }
                            PhoneShell(
                                mirror = state.core.mirror,
                                send = state.core::send,
                                blob = state.core::blob,
                                file = state.core::file,
                                local = PhoneLocal(appearance = host.appearance.settings(), appVersion = BuildConfig.VERSION_NAME),
                                onLocal = ::local,
                                webs = host.platform.webs,
                                composer = composer,
                                picture = host.platform.picked::picture,
                            )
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
        runCatching { registerScreenCaptureCallback(mainExecutor, screenCaptured) }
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
        runCatching { unregisterScreenCaptureCallback(screenCaptured) }
        super.onStop()
    }

    override fun onDestroy() {
        if (host.platform.screen === this) host.platform.screen = null
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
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

    private fun running(): PhoneCore? = (host.state as? PhoneHost.State.Running)?.core

    private fun hand(uris: List<Uri>) {
        val then = picked ?: return
        picked = null
        then(uris.map(host.platform.picked::content))
    }

    /** A sign-in coming back from the browser, or a link to pair with a device. */
    private fun opened(intent: Intent?) {
        val uri = intent?.data ?: return
        if (host.platform.oauth.handleCallbackUri(uri)) return
        val core = running()
        if (core == null) waitingLink = uri.toString() else pair(core, uri.toString())
    }

    private fun pair(core: PhoneCore, link: String) {
        waitingLink = null
        val profile = core.mirror.shared.pages.devices.value?.profile ?: return
        core.send(PhoneIntent.Act(Act.Devices(profile, DevicesAct.PairByLink(link))))
    }

    /** What Settings leaves to the app. */
    private fun local(action: SettingsAction) {
        when (action) {
            is SettingsAction.SetAppearance -> host.lookAs(action.appearance.mode())
            SettingsAction.ReportProblem -> report(offer = false)
            SettingsAction.ContactSupport -> ShellPlatform.openExternalUrl(this, SUPPORT)
            is SettingsAction.CopyFingerprint -> ShellPlatform.copyToClipboard(this, action.fingerprint)
            // Stand-in until the core asks for notifications: Android's own
            // settings for the app are where they are turned on.
            SettingsAction.EnableNotifications, SettingsAction.OpenNotificationSettings -> openNotificationSettings()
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

    private fun openNotificationSettings() {
        startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
    }

    private companion object {
        const val SUPPORT = "https://amux.sh/support"
    }
}

private fun AppearanceMode.settings(): SettingsAppearance = when (this) {
    AppearanceMode.System -> SettingsAppearance.System
    AppearanceMode.Light -> SettingsAppearance.Light
    AppearanceMode.Dark -> SettingsAppearance.Dark
}

private fun SettingsAppearance.mode(): AppearanceMode = when (this) {
    SettingsAppearance.System -> AppearanceMode.System
    SettingsAppearance.Light -> AppearanceMode.Light
    SettingsAppearance.Dark -> AppearanceMode.Dark
}
