package sh.amux.android

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import java.io.File
import java.util.TimeZone
import java.util.concurrent.Executors
import kotlinx.coroutines.MainScope
import sh.amux.appcore.HostNews
import sh.amux.appphone.PhoneConfig
import sh.amux.appphone.Showing
import sh.amux.appvalues.Found
import sh.amux.appvalues.Lifecycle
import sh.amux.appvalues.StartConfig
import sh.amux.bridge.PhoneApp
import sh.amux.bridge.phoneStart
import sh.amux.bridge.previewsLive
import sh.amux.core.mirror.PhoneCore
import sh.amux.core.runtime.AndroidLocalDiscovery
import sh.amux.core.runtime.AndroidNetworkWatch
import sh.amux.core.runtime.InstallationPaths
import sh.amux.design.AppearanceMode
import sh.amux.shell.AndroidSpeechDictation
import sh.amux.shell.OAuthBrowser
import sh.amux.shell.PageWebs

/**
 * The phone app for the life of the process: its core started over the
 * installation, and everything only Android knows told to it as it happens,
 * whether or not an activity is on screen.
 */
class PhoneHost(
    private val context: Context,
    private val version: String,
    private val deviceName: String,
    /** The account service's address. */
    cloud: String,
    /** Whether the phone looks round its local network itself; a test tells it what is there instead. */
    private val discovers: Boolean = true,
) {
    sealed interface State {
        data object Starting : State
        class Failed(val why: String) : State
        class Running(val core: PhoneCore) : State
    }

    var state: State by mutableStateOf(State.Starting)
        private set

    /** Where the app's own look follows: the system's, or one the person picked. */
    var appearance: AppearanceMode by mutableStateOf(readAppearance())
        private set

    val platform = PhonePlatform(
        context = context,
        kept = File(context.filesDir, "kept"),
        cloud = cloud,
        webs = PageWebs(context),
        dictation = AndroidSpeechDictation(context),
        oauth = OAuthBrowser(context),
    )

    private val main = Handler(Looper.getMainLooper())

    /** Calls into the installation that block until it has carried them out, in order. */
    private val feeding = Executors.newSingleThreadExecutor { Thread(it, "amux-lifecycle") }
    private var app: PhoneApp? = null
    private var foreground = false
    private val discovery = AndroidLocalDiscovery(context, handOver = { found -> app?.discovered(found) })
    private val network = AndroidNetworkWatch(context, MainScope())

    /** Starts the core, off the main thread since it waits for every profile's store. */
    fun start(config: (StartConfig) -> StartConfig = { it }) {
        state = State.Starting
        val dir = InstallationPaths.installationDir(context)
        val start = config(
            StartConfig(
                dataDir = dir.absolutePath,
                deviceName = deviceName,
                autoReports = false,
                discoveryScope = "",
                lan = true,
                lanBind = null,
                logPath = File(dir, "runtime.log").absolutePath,
                relayQuic = null,
                relayRoot = null,
                relayTcp = null,
                telemetry = false,
            ),
        )
        feeding.execute {
            val started = runCatching { phoneStart(start, PhoneConfig(newAgent = Showing.PAGE, settings = Showing.PAGE, systemBack = true)) }
            main.post { started.fold(::running, { state = State.Failed(it.message ?: it.javaClass.simpleName) }) }
        }
    }

    private fun running(app: PhoneApp) {
        this.app = app
        platform.app = app
        val core = PhoneCore(app, post = { main.post(it) }, run = platform::run)
        platform.core = core
        state = State.Running(core)
        core.host(HostNews.Version(version))
        core.host(HostNews.Zone(TimeZone.getDefault().id))
        crashes().forEach { core.host(HostNews.Crashed(it)) }
        ProcessLifecycleOwner.get().lifecycle.addObserver(Following(core))
        network.start { feed(Lifecycle.NETWORK_CHANGED) }
    }

    /** The app in front, put away, and suspended once nothing it serves is still open. */
    private inner class Following(private val core: PhoneCore) : DefaultLifecycleObserver {
        override fun onStart(owner: LifecycleOwner) {
            foreground = true
            if (discovers) discovery.start()
            core.host(HostNews.Foreground(true))
            feed(Lifecycle.FOREGROUND)
        }

        override fun onStop(owner: LifecycleOwner) {
            foreground = false
            discovery.stop()
            core.host(HostNews.Foreground(false))
            feed(Lifecycle.BACKGROUND)
            feeding.execute {
                // A preview's connections stay a while, so a trip to the
                // password manager in the middle of a form keeps its page.
                val until = System.currentTimeMillis() + PREVIEW_GRACE_MS
                while (previewsLive() && !foreground && System.currentTimeMillis() < until) Thread.sleep(250)
                if (!foreground) runCatching { app?.lifecycle(Lifecycle.SUSPENDING) }
            }
        }
    }

    /** The devices found on the local network, as the system's browse would hand them over. */
    fun discovered(found: List<Found>) {
        app?.discovered(found)
    }

    private fun feed(input: Lifecycle) {
        feeding.execute { runCatching { app?.lifecycle(input) }.onFailure { Log.w(TAG, "$input not carried", it) } }
    }

    /**
     * The app's crashes since it last looked, as the system wrote them down,
     * each told once.
     */
    private fun crashes(): List<ByteArray> {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return emptyList()
        val manager = context.getSystemService(ActivityManager::class.java) ?: return emptyList()
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        val seen = prefs.getLong(CRASHES_SEEN, 0)
        val exits = manager.getHistoricalProcessExitReasons(context.packageName, 0, 0)
            .filter { it.timestamp > seen }
            .filter { it.reason == ApplicationExitInfo.REASON_CRASH || it.reason == ApplicationExitInfo.REASON_CRASH_NATIVE }
        exits.maxOfOrNull { it.timestamp }?.let { prefs.edit().putLong(CRASHES_SEEN, it).apply() }
        return exits.map { exit ->
            exit.traceInputStream?.use { it.readBytes() }
                ?: "${exit.description.orEmpty()}\nat ${exit.timestamp}".toByteArray()
        }
    }

    /** Stand-in until the core keeps the app's look: kept by the app, as it always was. */
    fun lookAs(mode: AppearanceMode) {
        appearance = mode
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(APPEARANCE, mode.name).apply()
    }

    private fun readAppearance(): AppearanceMode {
        val raw = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(APPEARANCE, null)
        return AppearanceMode.entries.firstOrNull { it.name == raw } ?: AppearanceMode.System
    }

    private companion object {
        const val TAG = "amux-phone"
        const val PREFS = "amux-phone"
        const val CRASHES_SEEN = "crashes-seen"
        const val APPEARANCE = "appearance"
        const val PREVIEW_GRACE_MS = 25_000L
    }
}
