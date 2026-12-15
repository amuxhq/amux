package sh.amux.android

import sh.amux.words.CalloutKey

import android.app.Activity
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.view.Choreographer
import android.view.MotionEvent
import android.view.PixelCopy
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.webkit.WebView
import android.view.inspector.WindowInspector
import androidx.activity.ComponentActivity
import androidx.compose.ui.node.RootForTest
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import java.io.ByteArrayOutputStream
import java.io.File
import java.lang.ref.WeakReference
import java.net.URI
import java.nio.charset.StandardCharsets
import java.util.Base64
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.put
import sh.amux.core.runtime.AccountId
import sh.amux.core.runtime.AmuxCloudService
import sh.amux.core.runtime.CloudEndpoint
import sh.amux.core.runtime.Entitlement
import sh.amux.core.runtime.EntitlementSource
import sh.amux.core.runtime.Grant
import sh.amux.core.runtime.HostId
import sh.amux.core.runtime.PairingStore
import sh.amux.core.runtime.RuntimeCoordinator
import sh.amux.core.runtime.SignInIntent
import sh.amux.core.runtime.StoreBundle
import sh.amux.core.runtime.id
import sh.amux.design.AppearanceMode
import sh.amux.push.PushPrivateKey
import sh.amux.push.Said
import sh.amux.push.SealedPush
import sh.amux.push.Wants
import sh.amux.shell.PairingModal
import sh.amux.shell.Route
import sh.amux.shell.ShellAction
import sh.amux.shell.Tab
import sh.amux.testsupport.CloudCall
import sh.amux.testsupport.CloudScript
import sh.amux.testsupport.DoorArgs
import sh.amux.testsupport.DoorCodec
import sh.amux.testsupport.DoorFound
import sh.amux.testsupport.DoorReading
import sh.amux.testsupport.DoorReply
import sh.amux.testsupport.DoorRequest
import sh.amux.testsupport.ScriptedCloudService
import sh.amux.testsupport.ScriptedCloudState
import sh.amux.testsupport.ScriptedWebAuth
import sh.amux.testsupport.VisibleElement
import sh.amux.testsupport.VisibleFrame
import sh.amux.testsupport.VisibleState
import sh.amux.appvalues.Found
import sh.amux.words.name
import sh.amux.appcore.AccountNews
import sh.amux.appcore.Act
import sh.amux.appcore.DevicesAct
import sh.amux.appcore.HostNews
import sh.amux.appcore.PairingStage
import sh.amux.appcore.SignInEnd
import sh.amux.appcore.SignInWent
import sh.amux.appcore.SignedIn
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.Tab as PhoneTab
import sh.amux.core.mirror.PhoneCore
import sh.amux.core.runtime.CloudError
import sh.amux.core.runtime.CloudException
import sh.amux.core.runtime.SignedInAccount
import sh.amux.features.act

/**
 * Debug-only bridge connecting incoming NDJSON door requests to the live
 * [MainActivity], Compose semantics tree, and embedded [Composition].
 */
internal object DoorHost {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val json = Json { ignoreUnknownKeys = true }

    @Volatile
    private var activityRef: WeakReference<Activity>? = null

    @Volatile
    private var composition: Composition? = null

    @Volatile
    private var scriptedCloud: ScriptedCloudService? = null

    @Volatile
    private var pendingMismatchSubject: String? = null

    /** The app on its phone core, where the launch asked for it in place of [composition]. */
    @Volatile
    private var phone: PhoneHost? = null

    @Volatile
    private var activeStartConfigJson: String? = null

    @Volatile
    private var activeCloudUrl: String? = null

    @Volatile
    private var activeInstallDir: File? = null

    private val _fontScaleOverride = MutableStateFlow<Float?>(null)
    val fontScaleOverride: StateFlow<Float?> = _fontScaleOverride.asStateFlow()

    fun attach(activity: Activity, currentComposition: Composition) {
        activityRef = WeakReference(activity)
        val intent = activity.intent
        val doorToken = doorTokenFromIntent(intent)
        if (doorToken == null) {
            composition = currentComposition
            return
        }
        val configured = configureFromIntent(activity, currentComposition, intent)
        if (configured == null) {
            composition = currentComposition
            return
        }
        composition = configured

        val doorPort = doorPortFromIntent(intent)
        if (doorPort != null) {
            DoorServer.start(doorPort, doorToken)
        }
    }

    fun onNewIntent(activity: Activity, intent: Intent?) {
        activityRef = WeakReference(activity)
        val doorToken = doorTokenFromIntent(intent) ?: return
        val doorPort = doorPortFromIntent(intent)
        if (doorPort != null) {
            DoorServer.start(doorPort, doorToken)
        }
    }

    fun detach(activity: Activity) {
        if (activityRef?.get() === activity) {
            activityRef = null
        }
    }

    private fun doorTokenFromIntent(intent: Intent?): String? =
        intent?.getStringExtra(DoorArgs.EXTRA_DOOR_TOKEN)?.trim()?.takeIf { it.isNotEmpty() }

    private fun doorPortFromIntent(intent: Intent?): Int? {
        if (intent == null) return null
        if (intent.hasExtra(DoorArgs.EXTRA_DOOR_PORT)) {
            val port = intent.getIntExtra(DoorArgs.EXTRA_DOOR_PORT, DoorArgs.DEFAULT_PORT)
            if (port in 1..65535) return port
        }
        val portString = intent.getStringExtra(DoorArgs.EXTRA_DOOR_PORT)
        if (!portString.isNullOrBlank()) {
            portString.toIntOrNull()?.takeIf { it in 1..65535 }?.let { return it }
        }
        if (intent.hasExtra(DoorArgs.EXTRA_START_CONFIG)) {
            return DoorArgs.DEFAULT_PORT
        }
        return null
    }

    private fun configureFromIntent(
        activity: Activity,
        currentComposition: Composition,
        intent: Intent?,
    ): Composition? {
        val rawConfig = intent?.getStringExtra(DoorArgs.EXTRA_START_CONFIG)
        if (rawConfig.isNullOrBlank()) {
            return currentComposition
        }
        if (rawConfig == activeStartConfigJson && composition === currentComposition) {
            return currentComposition
        }
        val config = try {
            DoorCodec.decodeStartConfig(rawConfig)
        } catch (_: Throwable) {
            return null
        }
        val rawObj = runCatching { json.parseToJsonElement(rawConfig) as? JsonObject }.getOrNull()
        val cloudUrl = rawObj?.optionalString("cloud_url")?.trim()?.takeIf { it.isNotEmpty() }
        val notificationsDismissed = rawObj?.optionalBoolean("notifications_dismissed") ?: true

        val app = activity.application as? AmuxApplication ?: return null
        val appContext = app.applicationContext

        val installDir = try {
            resolveDoorDataDir(appContext.filesDir, config.dataDir)
        } catch (_: IllegalArgumentException) {
            return null
        }
        val accountsFile = File(installDir.parentFile, "${installDir.name}-accounts.json")

        // Tear down the default composition completely before replacing it.
        currentComposition.shutdown()
        _fontScaleOverride.value = null

        if (config.freshStart) {
            installDir.deleteRecursively()
            accountsFile.delete()
        }

        activeCloudUrl = cloudUrl
        activeInstallDir = installDir

        if (config.phoneCore) {
            val parsedCloud = cloudUrl?.let(::parseHostPort)
            val cloudService = if (config.scriptedCloud) {
                val initialState = if (parsedCloud != null) {
                    ScriptedCloudState(
                        relayHost = parsedCloud.first,
                        relayPort = parsedCloud.second,
                    )
                } else {
                    ScriptedCloudState()
                }
                ScriptedCloudService(initialState).also { scriptedCloud = it }
            } else {
                scriptedCloud = null
                null
            }
            pendingMismatchSubject = null
            val host = PhoneHost(
                context = appContext,
                version = BuildConfig.VERSION_NAME,
                deviceName = config.deviceName ?: Composition.defaultDeviceName(),
                cloud = cloudUrl ?: CloudEndpoint.Production.baseUrl,
                discovers = config.useSystemDiscovery,
            )
            if (cloudService != null) {
                host.platform.signInOverride = { hint ->
                    kotlinx.coroutines.runBlocking {
                        val intent = if (hint == null) {
                            SignInIntent.Adding
                        } else {
                            SignInIntent.Returning(SignedInAccount(id = AccountId(hint), email = hint, displayName = null))
                        }
                        try {
                            val account = cloudService.signIn(intent, ScriptedWebAuth())
                            if (hint != null && !hint.equals(account.email, ignoreCase = true)) {
                                pendingMismatchSubject = account.id.value
                                val snap = cloudService.scripted
                                SignInWent.SignedIn(
                                    SignedIn(
                                        service = "http://${snap.relayHost}:${snap.relayPort}",
                                        subject = account.id.value,
                                        email = account.email,
                                        sessionToken = snap.token ?: "amux_session-${account.id.value}",
                                    ),
                                )
                            } else {
                                pendingMismatchSubject = null
                                val handover = cloudService.handOver(account.id)
                                val snap = cloudService.scripted
                                SignInWent.SignedIn(
                                    SignedIn(
                                        service = handover?.cloudUrl
                                            ?: "http://${snap.relayHost}:${snap.relayPort}",
                                        subject = account.id.value,
                                        email = account.email,
                                        sessionToken = handover?.sessionToken
                                            ?: snap.token ?: "amux_session-${account.id.value}",
                                    ),
                                )
                            }
                        } catch (error: CloudException) {
                            when (val kind = error.error) {
                                CloudError.Cancelled -> SignInWent.Cancelled
                                is CloudError.Refused -> SignInWent.Failed(kind.reason)
                                is CloudError.Network -> SignInWent.Failed(kind.message)
                                else -> SignInWent.Failed(error.message ?: "Sign-in failed")
                            }
                        }
                    }
                }
            }
            host.start { start ->
                start.copy(
                    dataDir = installDir.absolutePath,
                    logPath = File(installDir, "runtime.log").absolutePath,
                    discoveryScope = config.discoveryScope,
                    lan = config.lan,
                    lanBind = config.lanBind,
                    relayTcp = config.relayTcp,
                    relayQuic = config.relayQuic,
                    relayRoot = config.relayRoot,
                )
            }
            app.runOnPhone(host)
            phone = host
            activeStartConfigJson = rawConfig
            return currentComposition
        }

        val parsedCloud = cloudUrl?.let(::parseHostPort)
        val cloudService = when {
            config.scriptedCloud -> {
                val initialState = if (parsedCloud != null) {
                    ScriptedCloudState(
                        relayHost = parsedCloud.first,
                        relayPort = parsedCloud.second,
                    )
                } else {
                    ScriptedCloudState()
                }
                ScriptedCloudService(initialState).also { scriptedCloud = it }
            }
            cloudUrl != null -> {
                scriptedCloud = null
                AmuxCloudService(endpoint = CloudEndpoint.Production.copy(baseUrl = cloudUrl))
            }
            else -> {
                scriptedCloud = null
                null
            }
        }

        val overrides = CompositionOverrides(
            cloud = cloudService,
            authPresenter = if (config.scriptedCloud) ScriptedWebAuth() else null,
            options = RuntimeCoordinator.Options(
                discoveryScope = config.discoveryScope,
                lan = config.lan,
                lanBind = config.lanBind,
                relayTcp = config.relayTcp,
                relayQuic = config.relayQuic,
                relayRoot = config.relayRoot,
            ),
            useSystemDiscovery = config.useSystemDiscovery,
            deviceName = config.deviceName,
            installationDir = installDir,
            accountsFile = accountsFile,
        )

        val driven = Composition(context = appContext, overrides = overrides)
        if (notificationsDismissed) {
            driven.handleShellAction(ShellAction.Dismiss(CalloutKey.NOTIFICATIONS_OFFER), appContext)
        }
        app.replaceCompositionForTest(driven)
        activeStartConfigJson = rawConfig
        return driven
    }

    internal fun resolveDoorDataDir(filesDir: File, requested: String?): File {
        val baseDir = File(filesDir, "amux-door").canonicalFile
        val candidate = if (requested.isNullOrBlank()) {
            File(baseDir, "installation")
        } else {
            val raw = File(requested)
            if (raw.isAbsolute) raw else File(baseDir, requested)
        }.canonicalFile
        val basePath = baseDir.path
        val candidatePath = candidate.path
        require(candidatePath != basePath && candidatePath.startsWith("$basePath${File.separator}")) {
            "door data_dir must remain inside $basePath"
        }
        return candidate
    }

    fun isExtendedRequest(kind: String, obj: JsonObject): Boolean = when (kind) {
        "choose",
        "perform",
        "clear",
        "paste",
        "scroll",
        "screenshot",
        "triggerReport",
        "background",
        "foreground",
        "addAccount",
        "calls",
        "readRuntimeLog",
        "dismissNotifications",
        "bench",
        "web",
        "tapLink",
        -> true
        "tap" -> obj.optionalBoolean("long") == true
        "open" -> obj.optionalString("url") != null ||
            obj.optionalString("uri") != null ||
            obj.optionalString("screen")?.let { it.startsWith("https://") || it.startsWith("amux://") } == true
        "connect" -> obj.optionalString("relay").isNullOrBlank()
        "cloud" -> true
        else -> false
    }

    suspend fun handleExtended(kind: String, obj: JsonObject): String =
        withContext(Dispatchers.Main.immediate) {
            when (kind) {
                "bench" -> BenchDoor.handle(obj)
                "web" -> {
                    val script = obj.optionalString("script")
                        ?: return@withContext encodeError("web requires 'script'")
                    web(script)
                }
                "tapLink" -> {
                    val text = obj.optionalString("text")
                        ?: return@withContext encodeError("tapLink requires 'text'")
                    DoorCodec.encodeReply(tapLink(text))
                }
                "choose" -> {
                    val label = obj.optionalString("label")
                        ?: return@withContext encodeError("choose requires 'label'")
                    DoorCodec.encodeReply(choose(label))
                }
                "perform" -> {
                    val id = obj.optionalString("identifier") ?: obj.optionalString("id")
                        ?: return@withContext encodeError("perform requires 'identifier'")
                    val action = obj.optionalString("action")
                        ?: return@withContext encodeError("perform requires 'action'")
                    DoorCodec.encodeReply(perform(id, action))
                }
                "clear" -> {
                    val id = obj.optionalString("identifier") ?: obj.optionalString("id")
                        ?: return@withContext encodeError("clear requires 'identifier'")
                    DoorCodec.encodeReply(clear(id))
                }
                "paste" -> {
                    val id = obj.optionalString("identifier") ?: obj.optionalString("id")
                        ?: return@withContext encodeError("paste requires 'identifier'")
                    val text = obj.optionalString("text")
                        ?: return@withContext encodeError("paste requires 'text'")
                    DoorCodec.encodeReply(paste(id, text))
                }
                "scroll" -> {
                    val id = obj.optionalString("identifier") ?: obj.optionalString("id")
                    val direction = obj.optionalString("direction") ?: "bottom"
                    DoorCodec.encodeReply(scroll(id, direction))
                }
                "tap" -> {
                    val id = obj.optionalString("identifier") ?: obj.optionalString("id")
                        ?: return@withContext encodeError("tap requires 'identifier'")
                    DoorCodec.encodeReply(longPress(id))
                }
                "open" -> {
                    val url = obj.optionalString("url")
                        ?: obj.optionalString("uri")
                        ?: obj.optionalString("screen")
                        ?: return@withContext encodeError("open requires 'url' or 'screen'")
                    DoorCodec.encodeReply(openUrl(url))
                }
                "screenshot", "triggerReport" -> {
                    DoorCodec.encodeReply(triggerReport())
                }
                "background" -> {
                    DoorCodec.encodeReply(setBackground(true))
                }
                "foreground" -> {
                    DoorCodec.encodeReply(setBackground(false))
                }
                "connect" -> {
                    val relay = obj.optionalString("relay")?.takeIf { it.isNotBlank() }
                        ?: activeCloudUrl
                        ?: return@withContext encodeError("connect requires 'relay' or configured cloud_url")
                    val token = obj.optionalString("token")
                        ?: return@withContext encodeError("connect requires 'token'")
                    val user = obj.optionalString("user")
                        ?: return@withContext encodeError("connect requires 'user'")
                    val tier = obj.optionalString("tier") ?: "pro"
                    DoorCodec.encodeReply(connect(relay, token, user, tier))
                }
                "addAccount" -> {
                    val relay = obj.optionalString("relay")?.takeIf { it.isNotBlank() }
                        ?: activeCloudUrl
                        ?: return@withContext encodeError("addAccount requires 'relay' or configured cloud_url")
                    val token = obj.optionalString("token")
                        ?: return@withContext encodeError("addAccount requires 'token'")
                    val user = obj.optionalString("user")
                        ?: return@withContext encodeError("addAccount requires 'user'")
                    val tier = obj.optionalString("tier") ?: "pro"
                    DoorCodec.encodeReply(connect(relay, token, user, tier))
                }
                "cloud" -> {
                    val cloud = scriptedCloud
                        ?: return@withContext encodeError("launch did not enable scripted cloud")
                    val scriptObj = obj["cloud"] as? JsonObject
                        ?: return@withContext encodeError("cloud requires 'cloud' object")
                    var script = CloudScript.fromJsonObject(scriptObj)
                    val parsed = activeCloudUrl?.let(::parseHostPort)
                    if (parsed != null) {
                        if ("relayHost" !in scriptObj) {
                            script = script.copy(relayHost = parsed.first)
                        }
                        if ("relayPort" !in scriptObj) {
                            script = script.copy(relayPort = parsed.second)
                        }
                    }
                    cloud.scripted = script.toState()
                    DoorCodec.encodeReply(DoorReply.Ack)
                }
                "calls" -> {
                    val cloud = scriptedCloud
                    val formatted = cloud?.calls.orEmpty().map(::formatCloudCall)
                    val payload = buildJsonObject {
                        put("kind", "calls")
                        put(
                            "cloud",
                            buildJsonArray {
                                for (call in formatted) {
                                    add(JsonPrimitive(call))
                                }
                            },
                        )
                    }
                    json.encodeToString(JsonObject.serializer(), payload)
                }
                "readRuntimeLog" -> {
                    val dir = activeInstallDir
                        ?: return@withContext encodeError("app has not started")
                    val logFile = File(dir, "runtime.log")
                    val content = if (logFile.isFile) {
                        runCatching { logFile.readText(StandardCharsets.UTF_8) }.getOrDefault("")
                    } else {
                        ""
                    }
                    val payload = buildJsonObject {
                        put("kind", "log")
                        put("text", content)
                    }
                    json.encodeToString(JsonObject.serializer(), payload)
                }
                "dismissNotifications" -> {
                    if (phone != null) {
                        awaitFrame()
                        DoorCodec.encodeReply(DoorReply.Ack)
                    } else {
                        val comp = composition ?: return@withContext encodeError("app has not started")
                        val activity = activityRef?.get() ?: return@withContext encodeError("no activity on screen")
                        comp.handleShellAction(ShellAction.Dismiss(CalloutKey.NOTIFICATIONS_OFFER), activity)
                        awaitFrame()
                        DoorCodec.encodeReply(DoorReply.Ack)
                    }
                }
                else -> encodeError("no door request named $kind")
            }
        }

    suspend fun handle(request: DoorRequest): DoorReply = withContext(Dispatchers.Main.immediate) {
        when (request) {
            DoorRequest.Ping -> DoorReply.Ack
            DoorRequest.Ready -> {
                val reconciled = phone?.let(::phoneReady)
                    ?: ((composition?.runtime?.stores?.applied?.value ?: 0) > 0)
                DoorReply.Ready(pid = Process.myPid(), reconciled = reconciled)
            }
            DoorRequest.Query -> query()
            is DoorRequest.Tap -> tap(request.identifier, request.after)
            is DoorRequest.Type -> type(request.identifier, request.text)
            DoorRequest.Back -> back()
            is DoorRequest.Pair -> pairByLink(request.qr)
            is DoorRequest.Discovered -> injectDiscovered(request.found)
            is DoorRequest.Open -> open(request.screen, request.fixture)
            DoorRequest.Settle -> {
                settle()
                DoorReply.Ack
            }
            is DoorRequest.Capture -> capture(request.path)
            is DoorRequest.Connect -> connect(request.relay, request.token, request.user, request.tier)
            is DoorRequest.Cloud -> {
                val cloud = scriptedCloud
                    ?: return@withContext DoorReply.Error("launch did not enable scripted cloud")
                cloud.scripted = request.cloud.toState()
                DoorReply.Ack
            }
            is DoorRequest.Appearance -> setAppearance(request.appearance)
            is DoorRequest.FontScale -> setFontScale(request.scale)
            is DoorRequest.AwaitReconciled -> awaitReconciled(request.seconds)
            is DoorRequest.AwaitAgent -> awaitAgent(request.agent, request.seconds)
            DoorRequest.HpkeSelfCheck -> hpkeSelfCheck()
            DoorRequest.Shutdown -> {
                activityRef?.get()?.finishAffinity()
                DoorReply.Ack
            }
        }
    }

    // --- Semantics inspection & interaction --------------------------------

    private data class LocatedNode(
        val rootView: View,
        val node: SemanticsNode,
    )

    // What the chat benchmark's verbs (BenchDoor) read the app through.
    internal fun benchActivity(): Activity? = activityRef?.get()

    /** The app the benchmarks drive: on its phone core, or on the old runtime. */
    internal fun benchApp(): BenchApp? {
        if (phone != null) return phoneBench()
        val comp = composition ?: return null
        val row = { agent: String -> comp.runtime.stores.fleet.snapshot.rows.firstOrNull { it.name == agent } }
        return object : BenchApp {
            override fun home() = comp.router.openFleet()
            override fun has(agent: String) = row(agent) != null
            override fun open(agent: String) {
                row(agent)?.let { comp.router.push(Route.Conversation(it.card.agent)) }
            }
        }
    }

    // Ready once the core has opened the profile in front, which its list of
    // agents, on show at launch, comes with.
    private fun phoneReady(host: PhoneHost): Boolean =
        (host.state as? PhoneHost.State.Running)?.core?.mirror?.shared?.pages?.fleet?.value != null

    private fun phoneBench(): BenchApp? {
        val core = (phone?.state as? PhoneHost.State.Running)?.core ?: return null
        val row = { agent: String -> core.mirror.shared.agents.firstOrNull { it.row.card.name == agent } }
        return object : BenchApp {
            // A tab pressed while on show goes to its foot.
            override fun home() {
                if (core.mirror.frame.tab.value != PhoneTab.AGENTS) core.send(PhoneIntent.Tab(PhoneTab.AGENTS))
                core.send(PhoneIntent.Tab(PhoneTab.AGENTS))
            }

            override fun has(agent: String) = row(agent) != null
            override fun open(agent: String) {
                row(agent)?.menu?.open?.act?.let { core.send(PhoneIntent.Act(it)) }
            }
        }
    }

    /** The phone core's window, on screen in place of the old one. */
    fun attachPhone(activity: Activity) {
        activityRef = WeakReference(activity)
    }

    internal fun benchRoots(): List<Pair<View, RootForTest>> = composeRoots()

    private fun composeRoots(): List<Pair<View, RootForTest>> {
        val activity = activityRef?.get()
        val windowViews = runCatching { WindowInspector.getGlobalWindowViews() }
            .getOrElse { listOfNotNull(activity?.window?.decorView) }
            .filter { it.visibility == View.VISIBLE && it.isAttachedToWindow }

        val roots = mutableListOf<Pair<View, RootForTest>>()
        for (windowView in windowViews) {
            collectComposeRoots(windowView, roots)
        }
        return roots
    }

    private fun collectComposeRoots(view: View, out: MutableList<Pair<View, RootForTest>>) {
        if (view is RootForTest) {
            out.add(view to view)
        }
        if (view is ViewGroup) {
            for (i in 0 until view.childCount) {
                collectComposeRoots(view.getChildAt(i), out)
            }
        }
    }

    private suspend fun query(): DoorReply {
        val deadline = SystemClock.uptimeMillis() + 3_000L
        var activity = activityRef?.get()
        var roots = composeRoots()
        while ((activity == null || roots.isEmpty()) && SystemClock.uptimeMillis() < deadline) {
            delay(50)
            activity = activityRef?.get()
            roots = composeRoots()
        }
        if (activity == null) {
            return DoorReply.Error("no activity on screen")
        }
        val density = activity.resources.displayMetrics.density.coerceAtLeast(1f)
        if (roots.isEmpty()) {
            return DoorReply.Error("no Compose root attached")
        }

        val elements = mutableListOf<VisibleElement>()
        val loc = IntArray(2)
        for ((rootView, rootForTest) in roots) {
            rootView.getLocationOnScreen(loc)
            val offsetX = loc[0].toDouble()
            val offsetY = loc[1].toDouble()
            val rootNode = rootForTest.semanticsOwner.rootSemanticsNode
            collectVisibleElements(
                node = rootNode,
                offsetX = offsetX,
                offsetY = offsetY,
                density = density.toDouble(),
                out = elements,
            )
        }

        val comp = composition
        val activeStores = comp?.runtime?.stores
        val applied = activeStores?.applied?.value ?: 0
        val screenName = currentScreenName(comp)
        val effectiveFontScale = _fontScaleOverride.value
            ?: activity.resources.configuration.fontScale
        val appearanceName = when (comp?.appearanceMode?.value) {
            AppearanceMode.Dark -> "dark"
            AppearanceMode.Light -> "light"
            AppearanceMode.System, null -> "system"
        }

        return DoorReply.State(
            VisibleState(
                screen = screenName,
                fontScale = effectiveFontScale,
                appearance = appearanceName,
                elements = elements,
                reconciled = applied > 0,
                unconfirmed = 0,
            ),
        )
    }

    private fun collectVisibleElements(
        node: SemanticsNode,
        offsetX: Double,
        offsetY: Double,
        density: Double,
        out: MutableList<VisibleElement>,
    ) {
        val tag = node.config.getOrNull(SemanticsProperties.TestTag)
        if (!tag.isNullOrEmpty()) {
            val bounds = node.boundsInRoot
            val frame = VisibleFrame(
                x = (offsetX + bounds.left) / density,
                y = (offsetY + bounds.top) / density,
                width = bounds.width / density,
                height = bounds.height / density,
            )
            val label = DoorReading.label(node)
            val value = DoorReading.value(node)
            val enabled = SemanticsProperties.Disabled !in node.config
            val selected = node.config.getOrNull(SemanticsProperties.Selected)
            out.add(
                VisibleElement(
                    identifier = tag,
                    label = label,
                    value = value,
                    frame = frame,
                    enabled = enabled,
                    selected = selected,
                ),
            )
        }
        for (child in node.children) {
            collectVisibleElements(child, offsetX, offsetY, density, out)
        }
    }

    /**
     * Runs [script] in the page a preview's web view shows and answers
     * with what it evaluated to (as JSON), with the page's address and
     * title: the only way to read a page, which draws outside Compose.
     */
    private suspend fun web(script: String): String {
        val activity = activityRef?.get() ?: return encodeError("no activity on screen")
        val view = findWebView(activity.window.decorView)
            ?: return encodeError("no web view on screen")
        val result = CompletableDeferred<String?>()
        view.evaluateJavascript(script) { value -> result.complete(value) }
        val value = withTimeoutOrNull(10_000L) { result.await() }
            ?: return encodeError("the page did not answer within 10 seconds")
        val payload = buildJsonObject {
            put("kind", "web")
            put("value", value)
            put("url", view.url.orEmpty())
            put("title", view.title.orEmpty())
            put("progress", view.progress)
        }
        return json.encodeToString(JsonObject.serializer(), payload)
    }

    private fun findWebView(view: View): WebView? {
        if (view is WebView) return view
        if (view is ViewGroup) {
            for (index in 0 until view.childCount) {
                findWebView(view.getChildAt(index))?.let { return it }
            }
        }
        return null
    }

    private fun findByTag(identifier: String): LocatedNode? {
        // Search topmost window first so sheets and dialogs outrank underlying tabs.
        val roots = composeRoots().asReversed()
        for ((rootView, rootForTest) in roots) {
            val found = findNodeInSubtree(rootForTest.semanticsOwner.rootSemanticsNode) {
                it.config.getOrNull(SemanticsProperties.TestTag) == identifier
            }
            if (found != null) {
                return LocatedNode(rootView = rootView, node = found)
            }
        }
        return null
    }

    private fun findNodeInSubtree(
        node: SemanticsNode,
        predicate: (SemanticsNode) -> Boolean,
    ): SemanticsNode? {
        if (predicate(node)) return node
        for (child in node.children) {
            val found = findNodeInSubtree(child, predicate)
            if (found != null) return found
        }
        return null
    }

    private suspend fun tap(identifier: String, after: Double?): DoorReply {
        settle()
        val located = findByTag(identifier)
            ?: return DoorReply.Error("no element named $identifier")
        if (SemanticsProperties.Disabled in located.node.config) {
            return DoorReply.Error("$identifier is disabled")
        }
        if (after != null && after > 0.0) {
            delay((after * 1000.0).toLong())
        }

        // Prefer real Compose Semantics OnClick on the node, a clickable descendant, or ancestor.
        val clickNode = findClickableNode(located.node)
        val clickAction = clickNode?.config?.getOrNull(SemanticsActions.OnClick)?.action
        if (clickAction != null) {
            val invoked = clickAction.invoke()
            if (invoked) {
                awaitFrame()
                return DoorReply.Ack
            }
        }

        // Fall back to dispatching a real MotionEvent tap at the node's center.
        val bounds = located.node.boundsInRoot
        if (bounds.width <= 0f || bounds.height <= 0f) {
            return DoorReply.Error("$identifier has zero bounds and no OnClick action")
        }
        val cx = bounds.center.x
        val cy = bounds.center.y
        val downTime = SystemClock.uptimeMillis()
        val down = MotionEvent.obtain(downTime, downTime, MotionEvent.ACTION_DOWN, cx, cy, 0)
        val up = MotionEvent.obtain(downTime, downTime + 40L, MotionEvent.ACTION_UP, cx, cy, 0)
        try {
            located.rootView.dispatchTouchEvent(down)
            located.rootView.dispatchTouchEvent(up)
        } finally {
            down.recycle()
            up.recycle()
        }
        awaitFrame()
        return DoorReply.Ack
    }

    /**
     * Presses the item a person reads as [label] in whatever menu, sheet,
     * dialog or picker is up, as the iPhone door presses a menu item, an
     * alert's button or a tab by its title. The topmost window is searched
     * first so a menu outranks the screen under it; within a window an
     * element reported under that label wins over a node merely holding the
     * words, so a row named "ada" is pressed rather than a caption reading it.
     */
    private suspend fun choose(label: String): DoorReply {
        settle()
        for ((_, rootForTest) in composeRoots().asReversed()) {
            val root = rootForTest.semanticsOwner.rootSemanticsNode
            val target = findNodeInSubtree(root) { node ->
                !node.config.getOrNull(SemanticsProperties.TestTag).isNullOrEmpty() &&
                    DoorReading.label(node) == label &&
                    pressable(node) != null
            } ?: findNodeInSubtree(root) { node ->
                DoorReading.words(node).contains(label) && pressable(node) != null
            } ?: continue
            val press = pressable(target)!!
            if (SemanticsProperties.Disabled in press.config) {
                return DoorReply.Error("$label is disabled")
            }
            val wasMismatch = phone != null && label == "Cancel" &&
                (phone?.state as? PhoneHost.State.Running)?.core?.mirror?.shared?.pages?.account?.value?.end is SignInEnd.SomebodyElse
            val action = press.config.getOrNull(SemanticsActions.OnClick)?.action
            if (action == null || !action.invoke()) {
                return DoorReply.Error("$label did not take the press")
            }
            if (wasMismatch) {
                pendingMismatchSubject?.let { subject ->
                    pendingMismatchSubject = null
                    scriptedCloud?.forgetSession(AccountId(subject))
                }
            }
            awaitFrame()
            settle()
            return DoorReply.Ack
        }
        return DoorReply.Error("nothing on screen reads $label")
    }

    /**
     * Opens the link a person reads as [text] in a message, as tapping it
     * would. A link is a range of a text's words, not an element of its
     * own, so no tag or label reaches it: the topmost text whose words
     * hold [text] under a link is found and the link's own listener runs.
     */
    private suspend fun tapLink(text: String): DoorReply {
        settle()
        for ((_, rootForTest) in composeRoots().asReversed()) {
            var link: LinkAnnotation? = null
            findNodeInSubtree(rootForTest.semanticsOwner.rootSemanticsNode) { node ->
                link = node.config.getOrNull(SemanticsProperties.Text).orEmpty().firstNotNullOfOrNull { words ->
                    val start = words.text.indexOf(text)
                    if (start < 0) {
                        null
                    } else {
                        words.getLinkAnnotations(start, start + text.length)
                            .firstOrNull { it.start <= start && it.end >= start + text.length }
                            ?.item
                    }
                }
                link != null
            }
            val found = link ?: continue
            val listener = found.linkInteractionListener
                ?: return DoorReply.Error("the link at $text takes no tap")
            listener.onClick(found)
            awaitFrame()
            settle()
            return DoorReply.Ack
        }
        return DoorReply.Error("no link on screen reads $text")
    }

    /** The node itself or its nearest ancestor that takes a press. */
    private fun pressable(node: SemanticsNode): SemanticsNode? {
        var current: SemanticsNode? = node
        while (current != null) {
            if (current.config.getOrNull(SemanticsActions.OnClick) != null) return current
            current = current.parent
        }
        return null
    }

    /** Runs the element's accessibility action named [action], as TalkBack offers it. */
    private suspend fun perform(identifier: String, action: String): DoorReply {
        settle()
        val located = findByTag(identifier)
            ?: return DoorReply.Error("no element named $identifier")
        val actions = located.node.config.getOrNull(SemanticsActions.CustomActions).orEmpty()
        val named = actions.firstOrNull { it.label == action }
            ?: return DoorReply.Error(
                "$identifier offers no action named $action; it offers ${actions.map { it.label }}",
            )
        if (!named.action()) {
            return DoorReply.Error("$action on $identifier did not run")
        }
        awaitFrame()
        settle()
        return DoorReply.Ack
    }

    private suspend fun longPress(identifier: String): DoorReply {
        settle()
        val located = findByTag(identifier)
            ?: return DoorReply.Error("no element named $identifier")
        if (SemanticsProperties.Disabled in located.node.config) {
            return DoorReply.Error("$identifier is disabled")
        }
        val longClickAction = findLongClickableNode(located.node)
            ?.config
            ?.getOrNull(SemanticsActions.OnLongClick)
            ?.action
        if (longClickAction != null && longClickAction.invoke()) {
            awaitFrame()
            return DoorReply.Ack
        }
        return DoorReply.Error("$identifier has no OnLongClick action")
    }

    private fun findClickableNode(node: SemanticsNode): SemanticsNode? {
        if (node.config.getOrNull(SemanticsActions.OnClick) != null) return node
        val queue = ArrayDeque<SemanticsNode>()
        queue.addAll(node.children)
        while (queue.isNotEmpty()) {
            val current = queue.removeFirst()
            if (current.config.getOrNull(SemanticsActions.OnClick) != null) {
                return current
            }
            queue.addAll(current.children)
        }
        var parent = node.parent
        while (parent != null) {
            if (parent.config.getOrNull(SemanticsActions.OnClick) != null) {
                return parent
            }
            parent = parent.parent
        }
        return null
    }

    private fun findLongClickableNode(node: SemanticsNode): SemanticsNode? {
        if (node.config.getOrNull(SemanticsActions.OnLongClick) != null) return node
        var parent = node.parent
        while (parent != null) {
            if (parent.config.getOrNull(SemanticsActions.OnLongClick) != null) {
                return parent
            }
            parent = parent.parent
        }
        return null
    }

    private suspend fun type(identifier: String, text: String): DoorReply {
        settle()
        val located = findByTag(identifier)
            ?: return DoorReply.Error("no element named $identifier")
        val target = findEditableNode(located.node)
            ?: return typeOnKeyboard(identifier, text)
        if (SemanticsProperties.Disabled in target.config) {
            return DoorReply.Error("$identifier is disabled")
        }

        target.config.getOrNull(SemanticsActions.RequestFocus)?.action?.invoke()
        awaitFrame()

        val insertAction = target.config.getOrNull(SemanticsActions.InsertTextAtCursor)?.action
        if (insertAction != null && insertAction.invoke(AnnotatedString(text))) {
            awaitFrame()
            return DoorReply.Ack
        }

        val setTextAction = target.config.getOrNull(SemanticsActions.SetText)?.action
        if (setTextAction != null) {
            val existing = target.config.getOrNull(SemanticsProperties.EditableText)?.text.orEmpty()
            val updated = existing + text
            if (setTextAction.invoke(AnnotatedString(updated))) {
                awaitFrame()
                return DoorReply.Ack
            }
        }
        return DoorReply.Error("failed to type into $identifier")
    }

    /**
     * Types into what takes keys and holds no text, as a terminal does: each word and each
     * Return goes to the focused view as the on-screen keyboard sends it.
     */
    private suspend fun typeOnKeyboard(identifier: String, text: String): DoorReply {
        val typing = activityRef?.get()?.window?.currentFocus
            ?.takeIf { it.onCheckIsTextEditor() }
            ?.onCreateInputConnection(EditorInfo())
            ?: return DoorReply.Error("$identifier does not take text")
        for (line in text.split(Regex("(?<=\n)|(?=\n)")).filter { it.isNotEmpty() }) {
            typing.commitText(line, 1)
        }
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun paste(identifier: String, text: String): DoorReply {
        settle()
        val located = findByTag(identifier)
            ?: return DoorReply.Error("no element named $identifier")
        val target = findEditableNode(located.node)
            ?: return DoorReply.Error("$identifier does not take text")
        if (SemanticsProperties.Disabled in target.config) {
            return DoorReply.Error("$identifier is disabled")
        }

        target.config.getOrNull(SemanticsActions.RequestFocus)?.action?.invoke()
        awaitFrame()

        val insertAction = target.config.getOrNull(SemanticsActions.InsertTextAtCursor)?.action
        if (insertAction != null && insertAction.invoke(AnnotatedString(text))) {
            awaitFrame()
            return DoorReply.Ack
        }

        val setTextAction = target.config.getOrNull(SemanticsActions.SetText)?.action
        if (setTextAction != null) {
            val existing = target.config.getOrNull(SemanticsProperties.EditableText)?.text.orEmpty()
            if (setTextAction.invoke(AnnotatedString(existing + text))) {
                awaitFrame()
                return DoorReply.Ack
            }
        }
        return DoorReply.Error("failed to paste into $identifier")
    }

    private suspend fun clear(identifier: String): DoorReply {
        settle()
        val located = findByTag(identifier)
            ?: return DoorReply.Error("no element named $identifier")
        val target = findEditableNode(located.node)
            ?: return DoorReply.Error("$identifier does not take text")
        if (SemanticsProperties.Disabled in target.config) {
            return DoorReply.Error("$identifier is disabled")
        }

        target.config.getOrNull(SemanticsActions.RequestFocus)?.action?.invoke()
        awaitFrame()

        val setTextAction = target.config.getOrNull(SemanticsActions.SetText)?.action
        if (setTextAction != null && setTextAction.invoke(AnnotatedString(""))) {
            awaitFrame()
            return DoorReply.Ack
        }
        return DoorReply.Error("failed to clear $identifier")
    }

    private suspend fun scroll(identifier: String?, direction: String): DoorReply {
        settle()
        val located = if (!identifier.isNullOrBlank()) {
            findByTag(identifier)
                ?: return DoorReply.Error("no element named $identifier")
        } else {
            val topRoot = composeRoots().lastOrNull()
                ?: return DoorReply.Error("no Compose root attached")
            val scrollable = findNodeInSubtree(topRoot.second.semanticsOwner.rootSemanticsNode) {
                it.config.getOrNull(SemanticsActions.ScrollBy) != null
            } ?: return DoorReply.Error("no scrollable element on screen")
            LocatedNode(topRoot.first, scrollable)
        }

        val scrollNode = findScrollableNode(located.node)
            ?: return DoorReply.Error("no scrollable ancestor or descendant for ${identifier ?: "screen"}")
        val scrollAction = scrollNode.config.getOrNull(SemanticsActions.ScrollBy)?.action
            ?: return DoorReply.Error("element does not support ScrollBy")

        val deltaY = when (direction.lowercase()) {
            "bottom" -> 10_000f
            "top" -> -10_000f
            "down" -> 600f
            "up" -> -600f
            else -> return DoorReply.Error("unknown scroll direction: $direction")
        }
        val repeats = if (direction.equals("bottom", true) || direction.equals("top", true)) 3 else 1
        repeat(repeats) {
            scrollAction.invoke(0f, deltaY)
            awaitFrame()
        }
        settle()
        return DoorReply.Ack
    }

    private fun findScrollableNode(node: SemanticsNode): SemanticsNode? {
        if (node.config.getOrNull(SemanticsActions.ScrollBy) != null) return node
        var parent = node.parent
        while (parent != null) {
            if (parent.config.getOrNull(SemanticsActions.ScrollBy) != null) return parent
            parent = parent.parent
        }
        val queue = ArrayDeque<SemanticsNode>()
        queue.addAll(node.children)
        while (queue.isNotEmpty()) {
            val current = queue.removeFirst()
            if (current.config.getOrNull(SemanticsActions.ScrollBy) != null) return current
            queue.addAll(current.children)
        }
        return null
    }

    private fun findEditableNode(node: SemanticsNode): SemanticsNode? {
        if (node.config.getOrNull(SemanticsActions.SetText) != null ||
            node.config.getOrNull(SemanticsActions.InsertTextAtCursor) != null
        ) {
            return node
        }
        for (child in node.children) {
            val found = findEditableNode(child)
            if (found != null) return found
        }
        return null
    }

    private suspend fun back(): DoorReply {
        settle()
        val activity = activityRef?.get() as? ComponentActivity
            ?: return DoorReply.Error("no activity on screen")
        activity.onBackPressedDispatcher.onBackPressed()
        awaitFrame()
        return DoorReply.Ack
    }

    // --- Runtime, pairing, lifecycle & navigation --------------------------

    private suspend fun injectDiscovered(entries: List<DoorFound>): DoorReply {
        val converted = mutableListOf<Found>()
        for (entry in entries) {
            val id = HostId.parse(entry.hostId)
                ?: return DoorReply.Error("invalid host_id UUID: ${entry.hostId}")
            converted.add(
                Found(
                    hostId = id.bytes,
                    name = entry.name,
                    addrs = entry.addrs,
                    scope = entry.scope,
                    os = entry.os,
                ),
            )
        }
        phone?.let { host ->
            host.discovered(converted)
            awaitFrame()
            return DoorReply.Ack
        }
        val comp = composition ?: return DoorReply.Error("app has not started")
        val runtime = comp.runtime.awaitStarted()
            ?: return DoorReply.Error("runtime did not start")
        runtime.discovered(converted)
        comp.runtime.discovered(converted)
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun awaitPhoneCore(timeoutMs: Long = 30_000L): PhoneCore? {
        val host = phone ?: return null
        val deadline = SystemClock.elapsedRealtime() + timeoutMs
        while (SystemClock.elapsedRealtime() < deadline) {
            (host.state as? PhoneHost.State.Running)?.core?.let { return it }
            if (host.state is PhoneHost.State.Failed) return null
            delay(50L)
        }
        return (host.state as? PhoneHost.State.Running)?.core
    }

    /** Pairs with the device the link is for, as scanning its code and pressing Pair does. */
    private suspend fun pairByLink(link: String): DoorReply {
        if (phone != null) {
            val core = awaitPhoneCore()
                ?: return DoorReply.Error("this phone’s runtime did not start")
            val deadline = SystemClock.elapsedRealtime() + 30_000L
            var profile = core.mirror.shared.pages.fleet.value?.profile
                ?: core.mirror.shared.pages.devices.value?.profile
                ?: core.mirror.shared.pages.accounts.value?.accounts?.firstOrNull { it.inFront }?.profile
            while (profile == null && SystemClock.elapsedRealtime() < deadline) {
                delay(50L)
                profile = core.mirror.shared.pages.fleet.value?.profile
                    ?: core.mirror.shared.pages.devices.value?.profile
                    ?: core.mirror.shared.pages.accounts.value?.accounts?.firstOrNull { it.inFront }?.profile
            }
            val p = profile ?: return DoorReply.Error("nothing is running")
            core.send(PhoneIntent.Act(Act.Devices(p, DevicesAct.PairByLink(link))))
            var pairing = core.mirror.shared.pages.devices.value?.pairing
            while (SystemClock.elapsedRealtime() < deadline) {
                pairing = core.mirror.shared.pages.devices.value?.pairing
                val stage = pairing?.stage
                if (stage is PairingStage.Compare || stage == PairingStage.Paired || stage is PairingStage.Ended) break
                delay(50L)
            }
            when (val stage = pairing?.stage) {
                is PairingStage.Compare -> {
                    stage.yes.act?.let { core.send(PhoneIntent.Act(it)) }
                    while (SystemClock.elapsedRealtime() < deadline) {
                        pairing = core.mirror.shared.pages.devices.value?.pairing
                        val next = pairing?.stage
                        if (next == PairingStage.Paired || next is PairingStage.Ended) break
                        delay(50L)
                    }
                    if (pairing?.stage != PairingStage.Paired) {
                        return DoorReply.Error("the machine was not trusted: ${pairing?.stage}")
                    }
                }
                PairingStage.Paired -> Unit
                else -> return DoorReply.Error("the pairing was refused: $stage")
            }
            val name = pairing!!.name
            pairing.putAway.act?.let { core.send(PhoneIntent.Act(it)) }
            awaitFrame()
            return DoorReply.Paired(host = name)
        }
        val stores = awaitActiveStores()
            ?: return DoorReply.Error("nothing is running")
        if (!stores.pairLink(link)) {
            return DoorReply.Error("nothing is running")
        }
        val pairing = stores.pairing
        pairing.settles { it is PairingStore.Phase.Comparing || it is PairingStore.Phase.Ended }
        if (pairing.snapshot.phase !is PairingStore.Phase.Comparing) {
            return DoorReply.Error("the pairing was refused: ${pairing.snapshot.phase}")
        }
        stores.agreeToPair(introduce = false)
        pairing.settles { it == PairingStore.Phase.Paired || it is PairingStore.Phase.Ended }
        if (pairing.snapshot.phase != PairingStore.Phase.Paired) {
            return DoorReply.Error("the machine was not trusted: ${pairing.snapshot.phase}")
        }
        val name = pairing.snapshot.name.orEmpty()
        stores.leavePairing()
        return DoorReply.Paired(host = name)
    }

    private suspend fun PairingStore.settles(done: (PairingStore.Phase?) -> Boolean) {
        withTimeoutOrNull(30_000L) { state.first { done(it.phase) } }
    }

    private suspend fun openUrl(url: String): DoorReply {
        if (phone != null) {
            val core = awaitPhoneCore()
                ?: return DoorReply.Error("this phone’s runtime did not start")
            val profile = core.mirror.shared.pages.fleet.value?.profile
                ?: core.mirror.shared.pages.devices.value?.profile
                ?: core.mirror.shared.pages.accounts.value?.accounts?.firstOrNull { it.inFront }?.profile
                ?: return DoorReply.Error("nothing is running")
            core.send(PhoneIntent.Act(Act.Devices(profile, DevicesAct.PairByLink(url))))
            awaitFrame()
            return DoorReply.Ack
        }
        val comp = composition ?: return DoorReply.Error("app has not started")
        if (comp.handleIncomingUri(Uri.parse(url)) == null) {
            return DoorReply.Error("unrecognized link")
        }
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun triggerReport(): DoorReply {
        when (val activity = activityRef?.get()) {
            is PhoneActivity -> activity.triggerReportOffer()
            is MainActivity -> activity.screenCaptureCallback.onScreenCaptured()
            else -> return DoorReply.Error("no MainActivity on screen")
        }
        awaitFrame()
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun setBackground(backgrounded: Boolean): DoorReply {
        phone?.let { host ->
            host.setBackgroundForTest(backgrounded)
            awaitFrame()
            return DoorReply.Ack
        }
        val comp = composition ?: return DoorReply.Error("app has not started")
        if (backgrounded) {
            comp.runtime.setActive(false)
            comp.runtime.suspending()
        } else {
            comp.runtime.setActive(true)
        }
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun awaitActiveStores(timeoutMs: Long = 30_000L): StoreBundle? {
        val comp = composition ?: return null
        val deadline = SystemClock.elapsedRealtime() + timeoutMs
        while (SystemClock.elapsedRealtime() < deadline) {
            val current = comp.runtime.stores
            if (current.profile != null) return current
            delay(50L)
        }
        return comp.runtime.stores.takeIf { it.profile != null }
    }

    private suspend fun connect(
        relay: String,
        token: String,
        user: String,
        tier: String,
    ): DoorReply {
        if (phone != null) {
            val core = awaitPhoneCore()
                ?: return DoorReply.Error("this phone’s runtime did not start")
            val email = if ('@' in user) user else "$user@example.com"
            core.host(
                HostNews.Account(
                    AccountNews.SignIn(
                        SignInWent.SignedIn(
                            SignedIn(
                                service = relay,
                                subject = user,
                                email = email,
                                sessionToken = token,
                            ),
                        ),
                    ),
                ),
            )
            val deadline = SystemClock.elapsedRealtime() + 15_000L
            while (SystemClock.elapsedRealtime() < deadline) {
                val acct = core.mirror.shared.pages.account.value?.account
                val ready = acct != null && (acct.email.equals(email, ignoreCase = true) || acct.label == user)
                if (ready) break
                delay(50L)
            }
            awaitFrame()
            return DoorReply.Ack
        }
        val comp = composition ?: return DoorReply.Error("app has not started")
        val account = AccountId(user)
        val result = comp.runtime.bind(
            account = account,
            cloudUrl = relay,
            sessionToken = token,
        )
        if (result.isFailure) {
            return DoorReply.Error(result.exceptionOrNull()?.message ?: "bind failed")
        }
        val entitlement = if (tier.equals("free", ignoreCase = true)) {
            Entitlement.None
        } else {
            Entitlement.Active(grant = Grant.Purchased(EntitlementSource.Web), renewsAtMs = null)
        }
        comp.accounts.entitlement(entitlement, forAccount = account)
        awaitFrame()
        return DoorReply.Ack
    }

    private fun open(screen: String, fixture: String?): DoorReply {
        val comp = composition ?: return DoorReply.Error("app has not started")
        val router = comp.router
        val stores = comp.runtime.stores
        val agent = fixture?.let { named ->
            stores.fleet.snapshot.rows.firstOrNull { row ->
                row.name == named || row.card.agent.toString() == named
            }
        }
        val host = fixture?.let { named ->
            stores.hosts.snapshot.run { hosts + ready + ignored }.firstOrNull { h ->
                h.name == named || h.id?.toString() == named
            }
        }
        when (screen) {
            "home", "agents" -> {
                router.openFleet()
            }
            "hosts", "computers" -> {
                router.selectTab(Tab.Hosts)
                router.popToRoot()
            }
            "settings", "you" -> router.push(Route.Settings)
            "new-agent" -> router.push(Route.NewAgent())
            "settled" -> router.push(Route.Settled)
            "paywall" -> router.push(Route.Paywall(router.snapshot.tab))
            "pair" -> {
                val id = host?.id ?: return DoorReply.Error("no host named ${fixture.orEmpty()}")
                router.presentPairing(PairingModal.Device(id))
            }
            "host" -> {
                val id = host?.id ?: return DoorReply.Error("no host named ${fixture.orEmpty()}")
                router.push(Route.Host(id))
            }
            "conversation" -> {
                val row = agent ?: return DoorReply.Error("no agent named ${fixture.orEmpty()}")
                router.push(Route.Conversation(row.card.agent))
            }
            else -> return DoorReply.Error("the running app has no page named $screen")
        }
        return DoorReply.Ack
    }

    private suspend fun setAppearance(name: String): DoorReply {
        val comp = composition ?: return DoorReply.Error("app has not started")
        val mode = when (name.lowercase()) {
            "light" -> AppearanceMode.Light
            "dark" -> AppearanceMode.Dark
            "system" -> AppearanceMode.System
            else -> return DoorReply.Error("no appearance named $name")
        }
        comp.setAppearanceMode(mode)
        awaitFrame()
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun setFontScale(scale: Float): DoorReply {
        if (scale <= 0f || scale > 4f) {
            return DoorReply.Error("invalid fontScale: $scale")
        }
        _fontScaleOverride.value = scale
        awaitFrame()
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun awaitReconciled(seconds: Double): DoorReply {
        val deadline = SystemClock.elapsedRealtime() + (seconds * 1000.0).toLong()
        phone?.let { host ->
            while (SystemClock.elapsedRealtime() < deadline) {
                if (phoneReady(host)) return DoorReply.Ack
                (host.state as? PhoneHost.State.Failed)?.let { return DoorReply.Error("the phone core did not start: ${it.why}") }
                delay(50L)
            }
            return DoorReply.Error("the phone core did not start")
        }
        val comp = composition ?: return DoorReply.Error("app has not started")
        while (SystemClock.elapsedRealtime() < deadline) {
            if (comp.runtime.stores.applied.value > 0) return DoorReply.Ack
            delay(50L)
        }
        return DoorReply.Error("never saw the fleet reconciled")
    }

    private suspend fun awaitAgent(agent: String, seconds: Double): DoorReply {
        val deadline = SystemClock.elapsedRealtime() + (seconds * 1000.0).toLong()
        phone?.let {
            // The core lists agents only while their list is on screen.
            (it.state as? PhoneHost.State.Running)?.core?.let { core ->
                if (core.mirror.frame.tab.value != PhoneTab.AGENTS) core.send(PhoneIntent.Tab(PhoneTab.AGENTS))
            }
            while (SystemClock.elapsedRealtime() < deadline) {
                if (phoneBench()?.has(agent) == true) return DoorReply.Ack
                delay(50L)
            }
            return DoorReply.Error("never saw agent $agent in the fleet")
        }
        val comp = composition ?: return DoorReply.Error("app has not started")
        while (SystemClock.elapsedRealtime() < deadline) {
            val found = comp.runtime.stores.fleet.snapshot.rows.any { row ->
                row.name == agent || row.card.agent.toString() == agent
            }
            if (found) return DoorReply.Ack
            delay(50L)
        }
        return DoorReply.Error("never saw agent $agent in the fleet")
    }

    private fun currentScreenName(comp: Composition?): String {
        val routerState = comp?.router?.snapshot ?: return "none"
        if (routerState.showsPairing) return "pair"
        if (routerState.accountSheetOpen) return "accounts"
        return when (routerState.topRoute) {
            null -> when (routerState.tab) {
                Tab.Agents -> "agents"
                Tab.Hosts -> "hosts"
            }
            is Route.Conversation -> "conversation"
            is Route.Review -> "review"
            is Route.File -> "file"
            is Route.Browser -> "browser"
            is Route.Terminal -> "terminal"
            is Route.Host -> "host"
            Route.Settled -> "settled"
            Route.Settings -> "settings"
            is Route.Usage -> "usage"
            is Route.Folder -> "folder"
            is Route.FilesSearch -> "files-search"
            is Route.NewAgent -> "new-agent"
            is Route.Paywall -> "paywall"
        }
    }

    // --- Frame settling & screen capture -----------------------------------

    private suspend fun settle() {
        awaitFrame()
        awaitFrame()
        awaitKeyboard()
        val deadline = SystemClock.elapsedRealtime() + 2_000L
        var quietFrames = 0
        while (SystemClock.elapsedRealtime() < deadline && quietFrames < 2) {
            val roots = composeRoots()
            val layoutBusy = roots.any { (view, _) -> view.isLayoutRequested }
            if (layoutBusy) {
                quietFrames = 0
            } else {
                quietFrames += 1
            }
            awaitFrame()
        }
    }

    /**
     * Waits for the keyboard a focused text field has asked for. It rises a
     * beat after the field takes focus, from another process; until it is up
     * the layout is quiet,
     * so without this a screen is pictured with the keyboard up or down by
     * chance. Bounded, since a field keeps its focus after Back lowers the
     * keyboard and then nothing more comes; the layout loop after this waits
     * out the keyboard's rise.
     */
    private suspend fun awaitKeyboard() {
        val keyboard = activityRef?.get()?.getSystemService(InputMethodManager::class.java) ?: return
        val deadline = SystemClock.elapsedRealtime() + 1_500L
        while (SystemClock.elapsedRealtime() < deadline) {
            val waiting = composeRoots().any { (view, _) ->
                val editor = view.findFocus()?.takeIf { it.onCheckIsTextEditor() && keyboard.isActive(it) }
                editor != null &&
                    ViewCompat.getRootWindowInsets(view)?.isVisible(WindowInsetsCompat.Type.ime()) != true
            }
            if (!waiting) return
            awaitFrame()
        }
    }

    private suspend fun awaitFrame() {
        val next = CompletableDeferred<Unit>()
        Choreographer.getInstance().postFrameCallback {
            next.complete(Unit)
        }
        next.await()
    }

    private suspend fun capture(requestedPath: String?): DoorReply {
        settle()
        val activity = activityRef?.get()
            ?: return DoorReply.Error("no activity on screen")
        val window = activity.window
            ?: return DoorReply.Error("activity has no window")
        val decor = window.decorView
        val width = decor.width
        val height = decor.height
        if (width <= 0 || height <= 0) {
            return DoorReply.Error("window has zero dimensions (${width}x$height)")
        }

        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val copyResult = CompletableDeferred<Int>()
        try {
            PixelCopy.request(
                window,
                bitmap,
                { code -> copyResult.complete(code) },
                mainHandler,
            )
        } catch (_: Throwable) {
            copyResult.complete(PixelCopy.ERROR_UNKNOWN)
        }
        if (copyResult.await() != PixelCopy.SUCCESS) {
            val canvas = Canvas(bitmap)
            decor.draw(canvas)
        }

        // Composite any overlay windows (ModalBottomSheet, AlertDialog) on top.
        val overlayViews = runCatching { WindowInspector.getGlobalWindowViews() }
            .getOrDefault(emptyList())
            .filter { it !== decor && it.visibility == View.VISIBLE && it.width > 0 && it.height > 0 }
        if (overlayViews.isNotEmpty()) {
            val mainLoc = IntArray(2)
            decor.getLocationOnScreen(mainLoc)
            val overlayLoc = IntArray(2)
            val canvas = Canvas(bitmap)
            for (overlay in overlayViews) {
                overlay.getLocationOnScreen(overlayLoc)
                canvas.save()
                canvas.translate(
                    (overlayLoc[0] - mainLoc[0]).toFloat(),
                    (overlayLoc[1] - mainLoc[1]).toFloat(),
                )
                overlay.draw(canvas)
                canvas.restore()
            }
        }

        val pngBytes = ByteArrayOutputStream().use { out ->
            bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
            out.toByteArray()
        }
        bitmap.recycle()

        val scale = activity.resources.displayMetrics.density
        if (!requestedPath.isNullOrBlank()) {
            val baseDir = File(activity.cacheDir, "door").canonicalFile
            val raw = File(requestedPath)
            val target = (if (raw.isAbsolute) raw else File(baseDir, requestedPath)).canonicalFile
            if (!target.path.startsWith("${baseDir.path}${File.separator}")) {
                return DoorReply.Error("capture path must remain inside ${baseDir.path}")
            }
            target.parentFile?.mkdirs()
            target.writeBytes(pngBytes)
            return DoorReply.Captured(
                path = target.absolutePath,
                width = width,
                height = height,
                scale = scale,
            )
        }
        val encoded = Base64.getEncoder().encodeToString(pngBytes)
        return DoorReply.Captured(
            path = null,
            width = width,
            height = height,
            scale = scale,
            base64 = encoded,
        )
    }

    /**
     * Proves real Android Conscrypt X25519 + HKDF-SHA256 + ChaCha20-Poly1305
     * HPKE decryption on-device using a Rust-sealed vector from `sealed-pushes.json`.
     */
    private fun hpkeSelfCheck(): DoorReply {
        val rawKey = Base64.getDecoder().decode(HPKE_VECTOR_PRIVATE_KEY_B64)
        val opened = SealedPush.open(HPKE_VECTOR_SEALED_B64, PushPrivateKey(rawKey))
            ?: return DoorReply.Error("Conscrypt HPKE self-check failed to decrypt Rust-sealed vector")
        val ask = opened.notice as? Said.Ask
        val run = ask?.wants as? Wants.Run
        if (opened.host != "11111111-1111-1111-1111-111111111111" ||
            opened.agent != "22222222-2222-2222-2222-222222222222" ||
            opened.name != "refactor-auth" ||
            run?.command != "deploy --prod\n--force" ||
            ask.why != "It ships"
        ) {
            return DoorReply.Error("Conscrypt HPKE self-check decoded unexpected payload: $opened")
        }
        return DoorReply.Ack
    }

    private fun parseHostPort(url: String): Pair<String, Int>? = try {
        val uri = URI(url)
        val host = uri.host?.takeIf { it.isNotBlank() } ?: return null
        val port = when {
            uri.port > 0 -> uri.port
            uri.scheme.equals("http", ignoreCase = true) -> 80
            else -> 443
        }
        host to port
    } catch (_: Throwable) {
        null
    }

    private fun formatCloudCall(call: CloudCall): String = when (call) {
        is CloudCall.SignIn -> when (val intent = call.intent) {
            SignInIntent.Adding -> "signIn select"
            is SignInIntent.Returning -> "signIn hint ${intent.account.email}"
        }
        is CloudCall.HandOver -> "handOver ${call.account.value}"
        is CloudCall.ForgetSession -> "forgetSession ${call.account.value}"
        is CloudCall.EntitlementRead -> "entitlement ${call.account.value}"
        is CloudCall.RecordPurchase -> "recordPurchase ${call.account.value}"
        is CloudCall.RequestDeletion -> "requestDeletion ${call.account.value}"
        is CloudCall.RegisterDevice -> "registerDevice ${call.account.value}"
        is CloudCall.RemoveDevice -> "removeDevice ${call.account.value}"
    }

    private fun encodeError(message: String): String =
        DoorCodec.encodeReply(DoorReply.Error(message))

    private fun JsonObject.optionalString(key: String): String? {
        val el = this[key] ?: return null
        if (el is JsonNull) return null
        val prim = el as? JsonPrimitive ?: return null
        return if (prim.isString) prim.content else prim.contentOrNull
    }

    private fun JsonObject.optionalBoolean(key: String): Boolean? =
        this[key]?.takeUnless { it is JsonNull }?.let { (it as? JsonPrimitive)?.booleanOrNull }

    private const val HPKE_VECTOR_PRIVATE_KEY_B64 = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
    private const val HPKE_VECTOR_SEALED_B64 =
        "IlAm5YC0RJf8NVkomvep6peArqUkZdIQs2cVTJSplw89OmKB/cIRPicXjYUnga5HQQagDKsckOQrnwXwvjNaA8/Me5OcvrbnSWLkfcAGB5NfI4/DJQqsGLS65l+aZtmyQeWeYEtg4l82uxx4YO0Iv0EaK9OLeNjrRtjzYSWtEFHciJE1BuPUF/246B5HTf7OWzG2KCSJQ3P7N9U/awtUP+kA591am/gxQel+TKZ7yYQHUA1JYIaSLqkqpHHSNfTZwKcC1WaMc3H2EQByy5UTQcyKQ9nS+ZMWHh017tPqUppdc2tLIXUQ4/gg2K7QU0YIE8BPb6e/Frpa8L/7YW0uYqSYSmE9cy3FBF0KQgrvvDRwmsilVw=="
}
