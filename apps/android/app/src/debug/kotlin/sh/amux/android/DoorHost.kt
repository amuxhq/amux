package sh.amux.android

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Process
import android.os.SystemClock
import android.view.Choreographer
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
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
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.put
import sh.amux.appcore.AccountNews
import sh.amux.appcore.Act
import sh.amux.appcore.Appearance
import sh.amux.appcore.DevicesAct
import sh.amux.appcore.HostNews
import sh.amux.appcore.PairingStage
import sh.amux.appcore.SignInEnd
import sh.amux.appcore.SignInWent
import sh.amux.appcore.SignedIn
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhonePage
import sh.amux.appphone.SheetKind
import sh.amux.appphone.Tab as PhoneTab
import sh.amux.appvalues.Found
import sh.amux.core.mirror.PhoneCore
import sh.amux.core.runtime.HostId
import sh.amux.features.act
import sh.amux.push.PushPrivateKey
import sh.amux.push.Said
import sh.amux.push.SealedPush
import sh.amux.push.Wants
import sh.amux.testsupport.CloudScript
import sh.amux.testsupport.DoorArgs
import sh.amux.testsupport.DoorCodec
import sh.amux.testsupport.DoorFound
import sh.amux.testsupport.DoorReply
import sh.amux.testsupport.DoorRequest
import sh.amux.testsupport.ScriptedSignIn
import sh.amux.testsupport.VisibleState
import sh.amux.appcore.Tool

/**
 * Debug-only bridge connecting incoming NDJSON door requests to the live
 * [MainActivity], what TalkBack finds in it ([Heard]), and [PhoneHost].
 */
internal object DoorHost {
    private val json = Json { ignoreUnknownKeys = true }

    @Volatile
    private var activityRef: WeakReference<Activity>? = null

    @Volatile
    private var scriptedSignIn: ScriptedSignIn? = null

    @Volatile
    private var pendingMismatchSubject: String? = null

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

    fun attach(activity: Activity) {
        activityRef = WeakReference(activity)
        val intent = activity.intent
        val doorToken = doorTokenFromIntent(intent)
        if (doorToken == null) {
            phone = (activity.application as? AmuxApplication)?.phoneOrNull
            return
        }
        configureFromIntent(activity, intent)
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

    private fun configureFromIntent(activity: Activity, intent: Intent?) {
        val rawConfig = intent?.getStringExtra(DoorArgs.EXTRA_START_CONFIG)
        if (rawConfig.isNullOrBlank()) {
            phone = (activity.application as? AmuxApplication)?.phone
            return
        }
        if (rawConfig == activeStartConfigJson && phone != null) {
            return
        }
        val config = try {
            DoorCodec.decodeStartConfig(rawConfig)
        } catch (_: Throwable) {
            return
        }
        val rawObj = runCatching { json.parseToJsonElement(rawConfig) as? JsonObject }.getOrNull()
        val cloudUrl = rawObj?.optionalString("cloud_url")?.trim()?.takeIf { it.isNotEmpty() }

        val app = activity.application as? AmuxApplication ?: return
        val appContext = app.applicationContext

        val installDir = try {
            resolveDoorDataDir(appContext.filesDir, config.dataDir)
        } catch (_: IllegalArgumentException) {
            return
        }

        _fontScaleOverride.value = null
        if (config.freshStart) {
            installDir.deleteRecursively()
        }

        activeCloudUrl = cloudUrl
        activeInstallDir = installDir

        val parsedCloud = cloudUrl?.let(::parseHostPort)
        val scripted = if (config.scriptedCloud) {
            val initial = if (parsedCloud != null) {
                CloudScript(relayHost = parsedCloud.first, relayPort = parsedCloud.second)
            } else {
                CloudScript()
            }
            ScriptedSignIn(initial).also { scriptedSignIn = it }
        } else {
            scriptedSignIn = null
            null
        }
        pendingMismatchSubject = null

        val host = PhoneHost(
            context = appContext,
            version = BuildConfig.VERSION_NAME,
            deviceName = config.deviceName ?: PhoneHost.defaultDeviceName(),
            cloud = cloudUrl ?: PhoneHost.CLOUD_PRODUCTION,
            discovers = config.useSystemDiscovery,
            notifies = rawObj?.optionalBoolean("notifications_dismissed") != true,
        )
        if (scripted != null) {
            host.platform.signInOverride = { hint ->
                scripted.signIn(hint) { mismatch -> pendingMismatchSubject = mismatch }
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
        app.replacePhone(host)
        phone = host
        activeStartConfigJson = rawConfig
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
        -> true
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
                "perform" -> {
                    val action = obj.optionalString("action")
                        ?: return@withContext encodeError("perform requires 'action'")
                    onNamed(obj) { if (it.own(action)) null else "offers no action named $action; it offers ${it.said.actions}" }
                }
                "clear" -> onField(obj) { typing ->
                    typing.performContextMenuAction(android.R.id.selectAll)
                    typing.commitText("", 1)
                }
                "paste" -> {
                    val text = obj.optionalString("text")
                        ?: return@withContext encodeError("paste requires 'text'")
                    val activity = activityRef?.get() ?: return@withContext encodeError("no activity on screen")
                    activity.getSystemService(ClipboardManager::class.java)
                        .setPrimaryClip(ClipData.newPlainText("pasted", text))
                    onField(obj) { it.performContextMenuAction(android.R.id.paste) }
                }
                "scroll" -> DoorCodec.encodeReply(scroll(obj.optionalString("direction") ?: "bottom"))
                "open" -> {
                    val url = obj.optionalString("url")
                        ?: obj.optionalString("uri")
                        ?: obj.optionalString("screen")
                        ?: return@withContext encodeError("open requires 'url' or 'screen'")
                    DoorCodec.encodeReply(openUrl(url))
                }
                "screenshot", "triggerReport" -> DoorCodec.encodeReply(triggerReport())
                "background" -> DoorCodec.encodeReply(setBackground(true))
                "foreground" -> DoorCodec.encodeReply(setBackground(false))
                "connect", "addAccount" -> {
                    val relay = obj.optionalString("relay")?.takeIf { it.isNotBlank() }
                        ?: activeCloudUrl
                        ?: return@withContext encodeError("$kind requires 'relay' or configured cloud_url")
                    val token = obj.optionalString("token")
                        ?: return@withContext encodeError("$kind requires 'token'")
                    val user = obj.optionalString("user")
                        ?: return@withContext encodeError("$kind requires 'user'")
                    val tier = obj.optionalString("tier") ?: "pro"
                    DoorCodec.encodeReply(connect(relay, token, user, tier))
                }
                "cloud" -> {
                    val scripted = scriptedSignIn
                        ?: return@withContext encodeError("launch did not enable scripted cloud")
                    val scriptObj = obj["cloud"] as? JsonObject
                        ?: return@withContext encodeError("cloud requires 'cloud' object")
                    var script = CloudScript.fromJsonObject(scriptObj)
                    val parsed = activeCloudUrl?.let(::parseHostPort)
                    if (parsed != null) {
                        if ("relayHost" !in scriptObj) script = script.copy(relayHost = parsed.first)
                        if ("relayPort" !in scriptObj) script = script.copy(relayPort = parsed.second)
                    }
                    scripted.script = script
                    DoorCodec.encodeReply(DoorReply.Ack)
                }
                "calls" -> {
                    val formatted = scriptedSignIn?.calls.orEmpty()
                    val payload = buildJsonObject {
                        put("kind", "calls")
                        put(
                            "cloud",
                            buildJsonArray {
                                for (call in formatted) add(JsonPrimitive(call))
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
                    awaitFrame()
                    DoorCodec.encodeReply(DoorReply.Ack)
                }
                else -> encodeError("no door request named $kind")
            }
        }

    suspend fun handle(request: DoorRequest): DoorReply = withContext(Dispatchers.Main.immediate) {
        when (request) {
            DoorRequest.Ping -> DoorReply.Ack
            DoorRequest.Ready -> {
                val reconciled = phone?.let(::phoneReady) == true
                DoorReply.Ready(pid = Process.myPid(), reconciled = reconciled)
            }
            DoorRequest.Query -> query()
            is DoorRequest.Tap -> tap(request.name, request.nth, request.after)
            is DoorRequest.Type -> onField(request.name, request.nth) { typing ->
                for (line in request.text.split(Regex("(?<=\n)|(?=\n)")).filter { it.isNotEmpty() }) {
                    typing.commitText(line, 1)
                }
            }
            DoorRequest.Back -> back()
            is DoorRequest.Pair -> pairByLink(request.qr)
            is DoorRequest.Discovered -> injectDiscovered(request.found)
            is DoorRequest.Open -> open(request.screen, request.fixture)
            DoorRequest.Settle -> {
                settle()
                DoorReply.Ack
            }
            is DoorRequest.Connect -> connect(request.relay, request.token, request.user, request.tier)
            is DoorRequest.Cloud -> {
                val scripted = scriptedSignIn
                    ?: return@withContext DoorReply.Error("launch did not enable scripted cloud")
                scripted.script = request.cloud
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

    // --- What is on screen, and acting on it -----------------------------

    internal fun benchActivity(): Activity? = activityRef?.get()

    internal fun benchApp(): BenchApp? {
        val core = (phone?.state as? PhoneHost.State.Running)?.core ?: return null
        val row = { agent: String -> core.mirror.shared.agents.firstOrNull { it.row.card.name == agent } }
        return object : BenchApp {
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

    private fun phoneReady(host: PhoneHost): Boolean =
        (host.state as? PhoneHost.State.Running)?.core?.mirror?.shared?.pages?.fleet?.value != null

    private fun query(): DoorReply {
        val activity = activityRef?.get() ?: return DoorReply.Error("no activity on screen")
        val core = (phone?.state as? PhoneHost.State.Running)?.core
        val appearanceName = when (core?.mirror?.shared?.pages?.appearance?.value?.wearing) {
            Appearance.DARK -> "dark"
            Appearance.LIGHT -> "light"
            Appearance.SYSTEM, null -> "system"
        }
        return DoorReply.State(
            VisibleState(
                screen = currentScreenName(core),
                width = activity.window.decorView.width / activity.resources.displayMetrics.density.toDouble(),
                fontScale = _fontScaleOverride.value ?: activity.resources.configuration.fontScale,
                appearance = appearanceName,
                elements = Heard.all().map { it.said },
                reconciled = phone?.let(::phoneReady) == true,
                unconfirmed = 0,
            ),
        )
    }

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

    private suspend fun named(name: String, nth: Int): Heard.One? {
        settle()
        return Heard.all().filter { it.said.name == name }.getOrNull(nth)
    }

    /** Does something to what is called that; why not, where it could not. */
    private suspend fun onNamed(obj: JsonObject, does: (Heard.One) -> String?): String {
        val name = obj.optionalString("name") ?: return encodeError("a name is required")
        val one = named(name, obj.optionalInt("nth") ?: 0) ?: return encodeError("nothing on screen is called $name")
        does(one)?.let { return encodeError("$name $it") }
        awaitFrame()
        return DoorCodec.encodeReply(DoorReply.Ack)
    }

    private suspend fun tap(name: String, nth: Int, after: Double?): DoorReply {
        val one = named(name, nth) ?: return DoorReply.Error("nothing on screen is called $name")
        if (!one.said.enabled) return DoorReply.Error("$name is disabled")
        if (after != null && after > 0.0) delay((after * 1000.0).toLong())
        val letsGo = name == "Cancel" &&
            (phone?.state as? PhoneHost.State.Running)?.core?.mirror?.shared?.pages?.account?.value?.end is SignInEnd.SomebodyElse
        if (!one.press()) return DoorReply.Error("$name did not take the press")
        if (letsGo) {
            pendingMismatchSubject?.let { subject ->
                pendingMismatchSubject = null
                scriptedSignIn?.forgetSession(subject)
            }
        }
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun onField(obj: JsonObject, does: (InputConnection) -> Unit): String {
        val name = obj.optionalString("name") ?: return encodeError("a name is required")
        return DoorCodec.encodeReply(onField(name, obj.optionalInt("nth") ?: 0, does))
    }

    /** Types as the keyboard does, into the field called that. */
    private suspend fun onField(name: String, nth: Int, does: (InputConnection) -> Unit): DoorReply {
        val one = named(name, nth) ?: return DoorReply.Error("nothing on screen is called $name")
        if (!one.said.enabled) return DoorReply.Error("$name is disabled")
        val deadline = SystemClock.elapsedRealtime() + 2_000L
        if (!one.press()) one.touch()
        // Words go to a terminal through a view beside the one that is heard.
        fun there() = typing().takeIf { one.said.role != "field" || one.focused() }
        while (there() == null && SystemClock.elapsedRealtime() < deadline) awaitFrame()
        does(there() ?: return DoorReply.Error("$name does not take text"))
        awaitFrame()
        return DoorReply.Ack
    }

    private fun typing(): InputConnection? =
        Heard.front()?.findFocus()
            ?.takeIf { it.onCheckIsTextEditor() }
            ?.onCreateInputConnection(EditorInfo())

    private suspend fun scroll(direction: String): DoorReply {
        settle()
        val (action, times) = when (direction) {
            "bottom" -> AccessibilityNodeInfo.ACTION_SCROLL_FORWARD to 50
            "top" -> AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD to 50
            "down" -> AccessibilityNodeInfo.ACTION_SCROLL_FORWARD to 1
            "up" -> AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD to 1
            else -> return DoorReply.Error("unknown scroll direction: $direction")
        }
        for (time in 0 until times) {
            val list = Heard.list() ?: return DoorReply.Error("nothing scrolls on screen")
            if (list.actionList.none { it.id == action } || !list.performAction(action)) break
            settle()
        }
        return DoorReply.Ack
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
        val host = phone ?: return DoorReply.Error("app has not started")
        host.discovered(converted)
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

    private suspend fun pairByLink(link: String): DoorReply {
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

    private suspend fun openUrl(url: String): DoorReply {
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

    private suspend fun triggerReport(): DoorReply {
        val activity = activityRef?.get() as? MainActivity
            ?: return DoorReply.Error("no MainActivity on screen")
        activity.triggerReportOffer()
        awaitFrame()
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun setBackground(backgrounded: Boolean): DoorReply {
        val host = phone ?: return DoorReply.Error("app has not started")
        host.setBackgroundForTest(backgrounded)
        awaitFrame()
        return DoorReply.Ack
    }

    private suspend fun connect(
        relay: String,
        token: String,
        user: String,
        @Suppress("UNUSED_PARAMETER") tier: String,
    ): DoorReply {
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

    private fun open(screen: String, fixture: String?): DoorReply {
        val core = (phone?.state as? PhoneHost.State.Running)?.core
            ?: return DoorReply.Error("app has not started")
        when (screen) {
            "home", "agents" -> {
                if (core.mirror.frame.tab.value != PhoneTab.AGENTS) core.send(PhoneIntent.Tab(PhoneTab.AGENTS))
                core.send(PhoneIntent.Tab(PhoneTab.AGENTS))
            }
            "hosts", "computers" -> {
                if (core.mirror.frame.tab.value != PhoneTab.DEVICES) core.send(PhoneIntent.Tab(PhoneTab.DEVICES))
                core.send(PhoneIntent.Tab(PhoneTab.DEVICES))
            }
            "settings", "you" -> core.send(PhoneIntent.Open(PhonePage.Settings))
            "new-agent" -> core.send(PhoneIntent.Open(PhonePage.NewAgent))
            "settled" -> core.send(PhoneIntent.Open(PhonePage.Settled))
            "paywall" -> core.send(PhoneIntent.Open(PhonePage.Pro))
            "conversation" -> {
                val row = fixture?.let { named ->
                    core.mirror.shared.agents.firstOrNull { it.row.card.name == named || it.row.card.agent.toString() == named }
                } ?: return DoorReply.Error("no agent named ${fixture.orEmpty()}")
                row.menu.open.act?.let { core.send(PhoneIntent.Act(it)) }
            }
            else -> return DoorReply.Error("the running app has no page named $screen")
        }
        return DoorReply.Ack
    }

    private suspend fun setAppearance(name: String): DoorReply {
        val core = awaitPhoneCore() ?: return DoorReply.Error("app has not started")
        val target = when (name.lowercase()) {
            "light" -> Appearance.LIGHT
            "dark" -> Appearance.DARK
            "system" -> Appearance.SYSTEM
            else -> return DoorReply.Error("no appearance named $name")
        }
        core.mirror.shared.pages.appearance.value?.choices
            ?.firstOrNull { it.appearance == target }
            ?.choose?.act?.let { core.send(PhoneIntent.Act(it)) }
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
        val host = phone ?: return DoorReply.Error("app has not started")
        while (SystemClock.elapsedRealtime() < deadline) {
            if (phoneReady(host)) return DoorReply.Ack
            (host.state as? PhoneHost.State.Failed)?.let {
                return DoorReply.Error("the phone core did not start: ${it.why}")
            }
            delay(50L)
        }
        return DoorReply.Error("the phone core did not start")
    }

    private suspend fun awaitAgent(agent: String, seconds: Double): DoorReply {
        val deadline = SystemClock.elapsedRealtime() + (seconds * 1000.0).toLong()
        val host = phone ?: return DoorReply.Error("app has not started")
        (host.state as? PhoneHost.State.Running)?.core?.let { core ->
            if (core.mirror.frame.tab.value != PhoneTab.AGENTS) core.send(PhoneIntent.Tab(PhoneTab.AGENTS))
        }
        while (SystemClock.elapsedRealtime() < deadline) {
            if (benchApp()?.has(agent) == true) return DoorReply.Ack
            delay(50L)
        }
        return DoorReply.Error("never saw agent $agent in the fleet")
    }

    private fun currentScreenName(core: PhoneCore?): String {
        val frame = core?.mirror?.frame ?: return "none"
        if (core.mirror.shared.pages.devices.value?.pairing != null) return "pair"
        when (frame.sheet.value?.kind) {
            SheetKind.ACCOUNTS -> return "accounts"
            SheetKind.NEW_AGENT -> return "new-agent"
            SheetKind.SETTINGS -> return "settings"
            null -> Unit
        }
        return when (val top = frame.stack.value.lastOrNull()?.page) {
            null -> when (frame.tab.value) {
                PhoneTab.AGENTS -> "agents"
                PhoneTab.DEVICES -> "hosts"
            }
            is PhonePage.Chat, is PhonePage.Message -> "conversation"
            is PhonePage.Tool -> when (top.v2) {
                Tool.Review -> "review"
                is Tool.File -> "file"
                is Tool.Folder -> "folder"
                is Tool.Page -> "browser"
                is Tool.Terminal -> "terminal"
                else -> "tool"
            }
            is PhonePage.DeviceFiles -> "folder"
            PhonePage.Settled -> "settled"
            PhonePage.Sandboxes -> "sandboxes"
            PhonePage.OverSandboxes -> "over-sandboxes"
            PhonePage.Secrets -> "secrets"
            PhonePage.Settings -> "settings"
            PhonePage.Usage, PhonePage.UsageAccount -> "usage"
            PhonePage.NewAgent -> "new-agent"
            PhonePage.Pro -> "paywall"
        }
    }

    // --- Frame settling -----------------------------------

    private suspend fun settle() {
        awaitFrame()
        awaitFrame()
        awaitKeyboard()
        val deadline = SystemClock.elapsedRealtime() + 2_000L
        var quietFrames = 0
        while (SystemClock.elapsedRealtime() < deadline && quietFrames < 2) {
            val layoutBusy = Heard.windows().any { it.isLayoutRequested }
            if (layoutBusy) quietFrames = 0 else quietFrames += 1
            awaitFrame()
        }
    }

    private suspend fun awaitKeyboard() {
        val keyboard = activityRef?.get()?.getSystemService(InputMethodManager::class.java) ?: return
        val deadline = SystemClock.elapsedRealtime() + 1_500L
        while (SystemClock.elapsedRealtime() < deadline) {
            val waiting = Heard.windows().any { view ->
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
        Choreographer.getInstance().postFrameCallback { next.complete(Unit) }
        next.await()
    }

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

    private fun encodeError(message: String): String =
        DoorCodec.encodeReply(DoorReply.Error(message))

    private fun JsonObject.optionalString(key: String): String? {
        val el = this[key] ?: return null
        if (el is JsonNull) return null
        val prim = el as? JsonPrimitive ?: return null
        return if (prim.isString) prim.content else prim.contentOrNull
    }

    private fun JsonObject.optionalInt(key: String): Int? = (this[key] as? JsonPrimitive)?.intOrNull

    private fun JsonObject.optionalBoolean(key: String): Boolean? =
        this[key]?.takeUnless { it is JsonNull }?.let { (it as? JsonPrimitive)?.booleanOrNull }

    private const val HPKE_VECTOR_PRIVATE_KEY_B64 = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="
    private const val HPKE_VECTOR_SEALED_B64 =
        "IlAm5YC0RJf8NVkomvep6peArqUkZdIQs2cVTJSplw89OmKB/cIRPicXjYUnga5HQQagDKsckOQrnwXwvjNaA8/Me5OcvrbnSWLkfcAGB5NfI4/DJQqsGLS65l+aZtmyQeWeYEtg4l82uxx4YO0Iv0EaK9OLeNjrRtjzYSWtEFHciJE1BuPUF/246B5HTf7OWzG2KCSJQ3P7N9U/awtUP+kA591am/gxQel+TKZ7yYQHUA1JYIaSLqkqpHHSNfTZwKcC1WaMc3H2EQByy5UTQcyKQ9nS+ZMWHh017tPqUppdc2tLIXUQ4/gg2K7QU0YIE8BPb6e/Frpa8L/7YW0uYqSYSmE9cy3FBF0KQgrvvDRwmsilVw=="
}
