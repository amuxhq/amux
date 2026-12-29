package sh.amux.android

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import java.nio.ByteBuffer
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.UUID
import java.util.concurrent.Executors
import sh.amux.appcore.AccountNews
import sh.amux.appcore.Act
import sh.amux.appcore.Area
import sh.amux.appcore.CopySaid
import sh.amux.appcore.CopyStep
import sh.amux.appcore.Effect
import sh.amux.appcore.Hearing
import sh.amux.appcore.HostNews
import sh.amux.appcore.NotificationKey
import sh.amux.appcore.Notifying
import sh.amux.appcore.PushDevice
import sh.amux.appcore.PushTransport
import sh.amux.appcore.SandboxesAct
import sh.amux.appcore.SignInWent
import sh.amux.appcore.SignedIn
import sh.amux.appcore.SystemPage
import sh.amux.appphone.PhoneIntent
import sh.amux.appvalues.AccountReply
import sh.amux.appvalues.AccountRequest
import sh.amux.bridge.FileRead
import sh.amux.bridge.PhoneAppInterface
import sh.amux.bridge.accountRequest
import sh.amux.core.mirror.PhoneCore
import sh.amux.core.runtime.DiscoverySource
import sh.amux.push.PushKeyFailure
import sh.amux.shell.DictationController
import sh.amux.shell.NotificationChannels
import sh.amux.shell.OAuthBrowser
import sh.amux.shell.PageWebs
import sh.amux.shell.ShellPlatform
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey

/**
 * What only the activity on screen can do: ask the person something in a
 * system screen of its own, and hear back.
 */
interface PhoneScreen {
    /** Where a file brought here off a device is to go; null when they want it nowhere. */
    fun saveAs(name: String, then: (Uri?) -> Unit)

    /** Whether the person lets the app listen. */
    fun askMicrophone(then: (Boolean) -> Unit)

    /** Whether the person lets the app notify them. */
    fun askToNotify(then: () -> Unit)
}

/**
 * What only Android can do for the phone's core: keep things between runs,
 * read what the person picked, open links and files, write what is copied
 * off a device, listen, sign in in the system's browser, look round the
 * local network, notify, and buy in Google Play.
 *
 * Every effect is done as the core says, and every answer goes back to it;
 * nothing here decides what the app does.
 */
class PhonePlatform(
    private val context: Context,
    /** The folder things are kept in between runs. */
    private val kept: File,
    /** The account service, as signing in and out name it. */
    private val cloud: String,
    val webs: PageWebs,
    private val dictation: DictationController,
    val oauth: OAuthBrowser,
    /** What looks round the local network; none where a test says what is there instead. */
    private val discovery: DiscoverySource?,
) {
    /**
     * The core, for what it is told on the main thread. What is answered off
     * it goes straight to [app], which is there before the core's first
     * screen asks for anything.
     */
    var core: PhoneCore? = null
    var app: PhoneAppInterface? = null
    var screen: PhoneScreen? = null
    val picked = PickedFiles(context)

    /** A picture of a chat's on show over everything, until it is put away. */
    var shown: ShownFile? by mutableStateOf(null)

    /** Keeps and reads in the order asked, off the main thread. */
    private val keeping = Executors.newSingleThreadExecutor { Thread(it, "amux-kept") }
    private val reading = Executors.newCachedThreadPool { Thread(it, "amux-read") }
    private val main = Handler(Looper.getMainLooper())

    /** Files being brought here off a device: where each goes, and the file its bytes gather in until they are all there. */
    private val copies = mutableMapOf<ByteKey, Copy>()

    private class Copy(val part: File, var to: Uri? = null)

    val store = PhoneStore(context, activity = { screen as? Activity }, tell = { core?.host(HostNews.Store(it)) })
    private val keys = AndroidPushKeyStore(context)
    private val prefs = context.getSharedPreferences("amux-phone", Context.MODE_PRIVATE)

    /** What was copied for amux, once the person is back from copying it. */
    private fun readClipboard(profile: ByteKey) {
        val words = ShellPlatform.copiedText(context) ?: return
        core?.send(PhoneIntent.Act(Act.Sandboxes(profile, SandboxesAct.Copied(words))))
    }

    fun run(effect: Effect) {
        when (effect) {
            is Effect.OpenUrl -> ShellPlatform.openExternalUrl(context, effect.v1)
            is Effect.Copy -> ShellPlatform.copyToClipboard(context, effect.v1)
            is Effect.ReadClipboard -> readClipboard(effect.profile)
            is Effect.ReadFile -> read(effect.source) { it }
            is Effect.ReadPicture -> read(effect.source) { blackedOut(it, effect.hidden) }
            is Effect.Share -> ShellPlatform.shareFile(context, File(effect.v1))
            is Effect.ShowFile -> show(effect.v1)
            // A phone has no editor or folder window of its own: the file
            // goes to whichever app the person picks for it.
            is Effect.EditFile -> ShellPlatform.openOrShareFile(context, File(effect.v1))
            is Effect.RevealFile -> ShellPlatform.shareFile(context, File(effect.v1))
            is Effect.CopyOut -> copyOut(effect.copy, effect.step)
            Effect.Listen -> listen()
            Effect.StopListening -> dictation.stop()
            // A phone's app is replaced by its store, never by itself, and
            // the system ends it, not the app.
            is Effect.Restart, Effect.Quit -> Unit
            is Effect.SignIn -> signIn(effect.hint)
            is Effect.Browse -> if (effect.v1) discovery?.start() else discovery?.stop()
            is Effect.OpenSettings -> openSettings(effect.v1)
            is Effect.ShareText -> open(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, effect.v1), null))
            Effect.AskToNotify -> askToNotify()
            Effect.ReadPushToken -> readPushToken()
            is Effect.NotificationKey -> notificationKey(effect.host, effect.make)
            is Effect.ForgetNotificationKey -> keeping.execute {
                runCatching { keys.removeKey(hostName(effect.host)) }.onFailure { Log.w(TAG, "could not forget a notification key", it) }
            }
            Effect.StorePlans -> store.plans()
            is Effect.Buy -> store.buy(effect.product)
            Effect.RestorePurchases -> store.restore()
            is Effect.FinishPurchase -> store.finish(effect.id)
            // The core's driver carries these with the profile's own sign-in.
            is Effect.EndSession, is Effect.DeleteAccount, is Effect.Sharing, is Effect.WantNotifications,
            is Effect.RegisterDevice, is Effect.RemoveDevice, is Effect.RecordPurchase, is Effect.RefreshEntitlement,
            -> Unit
            is Effect.Keep -> keep(effect.name, effect.bytes)
            is Effect.ReadKept -> {
                val name = effect.name
                keeping.execute {
                    val file = File(kept, name)
                    app?.kept(name, file.takeIf { it.isFile }?.readBytes())
                }
            }
            // The core's driver serves previews itself.
            is Effect.OpenProxy, is Effect.CloseProxy, is Effect.GuardSecrets, is Effect.SayWhatOpens, is Effect.LetIn -> Unit
            is Effect.PageFile -> webs.answer(effect.request, effect.answer)
            is Effect.KeepPreviewData -> webs.keepData(ByteKey(effect.profile).toString(), effect.workspaces)
        }
    }

    // --- the system's settings and sheets -----------------------------------

    private fun openSettings(page: SystemPage) {
        open(
            when (page) {
                SystemPage.APP -> Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                SystemPage.NOTIFICATIONS -> NotificationChannels.appNotificationSettingsIntent(context)
                SystemPage.WI_FI -> Intent(Settings.ACTION_WIFI_SETTINGS)
            },
        )
    }

    /** Over the activity on screen, or as a task of its own with none. */
    private fun open(intent: Intent) {
        val from = screen as? Activity
        if (from == null) intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        runCatching { (from ?: context).startActivity(intent) }.onFailure { Log.w(TAG, "nothing opens ${intent.action}", it) }
    }

    // --- notifications --------------------------------------------------------

    /**
     * Whether the app may notify. Android shows its question only until the
     * person has answered it, so once asked, anything short of allowed is
     * theirs to change in the system's settings.
     */
    fun notifying(): Notifying = when {
        NotificationChannels.queryStatus(context).permitted -> Notifying.ALLOWED
        prefs.getBoolean(ASKED_TO_NOTIFY, false) ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        -> Notifying.DENIED
        else -> Notifying.NOT_ASKED
    }

    private fun askToNotify() {
        val screen = screen
        if (screen == null) {
            if (FirebasePushBridge.isAvailable(context)) core?.host(HostNews.Notifying(notifying()))
            return
        }
        screen.askToNotify {
            prefs.edit().putBoolean(ASKED_TO_NOTIFY, true).apply()
            if (FirebasePushBridge.isAvailable(context)) core?.host(HostNews.Notifying(notifying()))
        }
    }

    /** Builds without Firebase's settings reach no push service, and say nothing. */
    private fun readPushToken() {
        reading.execute {
            if (!FirebasePushBridge.isAvailable(context)) return@execute
            FirebasePushBridge.fetchToken { token -> main.post { pushToken(token) } }
        }
    }

    fun pushToken(token: String) {
        core?.host(HostNews.PushToken(PushDevice(transport = PushTransport.FCM, sandbox = false, token = token)))
    }

    private fun notificationKey(host: ByteArray, make: Boolean) {
        keeping.execute {
            val name = hostName(host)
            val key = try {
                val held = keys.key(name) ?: if (make) keys.makeKey(name) else null
                held?.let { NotificationKey.Held(it.publicKey) } ?: NotificationKey.None
            } catch (_: PushKeyFailure) {
                NotificationKey.Unreadable
            }
            main.post { core?.host(HostNews.NotificationKey(host = host, key = key)) }
        }
    }

    // --- kept between runs ----------------------------------------------------

    /** Written whole beside where it goes, then moved there, so a reader finds the one or the other. */
    private fun keep(name: String, bytes: ByteArray?) {
        val file = File(kept, name)
        keeping.execute {
            if (bytes == null) {
                file.delete()
                return@execute
            }
            runCatching {
                file.parentFile?.mkdirs()
                val part = File(file.parentFile, ".${file.name}.part")
                part.writeBytes(bytes)
                check(part.renameTo(file)) { "could not move ${part.name} into place" }
            }.onFailure { Log.e(TAG, "could not keep $name", it) }
        }
    }

    // --- files ----------------------------------------------------------------

    private fun read(source: ULong, made: (ByteArray) -> ByteArray) {
        reading.execute {
            val read = picked.read(source).mapCatching(made)
            app?.fileRead(
                source,
                read.fold({ FileRead.Read(it) }, { FileRead.Failed(it.message ?: it.javaClass.simpleName) }),
            )
        }
    }

    /** A chat's file: a picture is shown over the app, anything else goes to the app that opens its kind. */
    private fun show(blob: BlobRef) {
        val bytes = app?.blob(blob.hash) ?: return
        val folder = File(context.cacheDir, "amux-files/${UUID.randomUUID()}").apply { mkdirs() }
        val file = File(folder, blob.name.ifEmpty { "file" })
        file.writeBytes(bytes)
        if (blob.mime.startsWith("image/")) {
            shown = ShownFile(blob.name, bytes, file)
        } else {
            ShellPlatform.openOrShareFile(context, file)
        }
    }

    // --- bringing a file here -------------------------------------------------

    private fun copyOut(copy: ByteKey, step: CopyStep) {
        when (step) {
            is CopyStep.Ask -> {
                val screen = screen ?: return said(copy, CopySaid.Nowhere)
                screen.saveAs(step.name) { uri ->
                    said(copy, uri?.let { CopySaid.To(it.toString()) } ?: CopySaid.Nowhere)
                }
            }
            is CopyStep.Bytes -> {
                val part = part(copy) ?: return
                keeping.execute { runCatching { part.appendBytes(step.v1) }.onFailure { failed(copy, it) } }
            }
            is CopyStep.Held -> {
                val bytes = app?.file(step.v1)?.bytes()
                    ?: return failed(copy, IllegalStateException("file content unavailable"))
                val part = part(copy) ?: return
                keeping.execute { runCatching { part.writeBytes(bytes) }.onFailure { failed(copy, it) } }
            }
            is CopyStep.Save -> {
                val part = part(copy) ?: return
                val to = Uri.parse(step.to)
                keeping.execute {
                    runCatching {
                        context.contentResolver.openOutputStream(to, "wt")!!.use { out -> part.inputStream().use { it.copyTo(out) } }
                        part.parentFile?.deleteRecursively()
                    }.fold({ main.post { copies.remove(copy); said(copy, CopySaid.Done) } }, { failed(copy, it) })
                }
            }
            is CopyStep.Share -> {
                val part = part(copy) ?: return
                val named = File(part.parentFile, step.name)
                keeping.execute {
                    runCatching { check(part.renameTo(named)) { "could not name ${step.name}" } }.fold(
                        {
                            main.post {
                                copies.remove(copy)
                                ShellPlatform.shareFile(context, named)
                                said(copy, CopySaid.Done)
                            }
                        },
                        { failed(copy, it) },
                    )
                }
            }
            CopyStep.Drop -> copies.remove(copy)?.let { gone -> keeping.execute { gone.part.parentFile?.deleteRecursively() } }
        }
    }

    /** The file a copy's bytes gather in, made on its first bytes. */
    private fun part(copy: ByteKey): File? {
        copies[copy]?.let { return it.part }
        val folder = File(context.cacheDir, "amux-copies/${UUID.randomUUID()}")
        val part = File(folder, "part")
        return runCatching {
            folder.mkdirs()
            part.createNewFile()
            copies[copy] = Copy(part)
            part
        }.getOrElse {
            failed(copy, it)
            null
        }
    }

    private fun failed(copy: ByteKey, error: Throwable) {
        main.post {
            copies.remove(copy)?.part?.parentFile?.deleteRecursively()
            said(copy, CopySaid.Failed(error.message ?: error.javaClass.simpleName))
        }
    }

    private fun said(copy: ByteKey, said: CopySaid) {
        core?.host(HostNews.CopyOut(copy = copy, said = said))
    }

    // --- listening ------------------------------------------------------------

    private fun listen() {
        val hear = { hearing: Hearing -> main.post { core?.host(HostNews.Hearing(hearing)) } }
        val screen = screen
        if (!dictation.isAvailable || screen == null) {
            hear(Hearing.Unavailable)
            return
        }
        screen.askMicrophone { allowed ->
            if (!allowed) {
                hear(Hearing.Denied)
                return@askMicrophone
            }
            hear(Hearing.Started)
            dictation.start(
                onPartial = { hear(Hearing.Heard(it)) },
                onFinal = {
                    hear(Hearing.Heard(it))
                    hear(Hearing.Ended)
                },
                onError = { hear(Hearing.Ended) },
            )
        }
    }

    // --- signing in -----------------------------------------------------------

    private fun signIn(hint: String?) {
        reading.execute {
            val went = signingIn(hint)
            main.post { core?.host(HostNews.Account(AccountNews.SignIn(went))) }
        }
    }

    /** Debug-only override used by journeys to drive scripted account sign-in. */
    @Volatile
    var signInOverride: ((String?) -> SignInWent)? = null

    private fun signingIn(hint: String?): SignInWent {
        signInOverride?.let { return it(hint) }
        val start = accountRequest(AccountRequest.StartSignIn(cloud = cloud, loginHint = hint))
        val page = (start as? AccountReply.SignInPage)?.v1 ?: return SignInWent.Failed(words(start))
        val returned = try {
            kotlinx.coroutines.runBlocking { oauth.present(page.url, page.callbackScheme) }
        } catch (_: kotlinx.coroutines.CancellationException) {
            return SignInWent.Cancelled
        } catch (error: Exception) {
            return SignInWent.Failed(error.message ?: "The sign-in page could not open.")
        }
        val finish = accountRequest(AccountRequest.FinishSignIn(cloud = cloud, page = page, callback = returned))
        val issued = (finish as? AccountReply.SignedIn)?.v1 ?: return SignInWent.Failed(words(finish))
        return SignInWent.SignedIn(SignedIn(service = cloud, subject = issued.account, email = issued.email, sessionToken = issued.token))
    }

    private fun words(reply: AccountReply): String = when (reply) {
        is AccountReply.Failed -> reply.v1.toString()
        else -> "The account service answered something this app does not read."
    }

    internal companion object {
        private const val TAG = "amux-platform"
        private const val ASKED_TO_NOTIFY = "asked-to-notify"

        /** A host as the keys for its notifications are filed, and as its pushes name it. */
        private fun hostName(host: ByteArray): String = ByteBuffer.wrap(host).let { UUID(it.long, it.long) }.toString()

        /** A picture with the parts the person hid painted over, in the frame's own unit scaled to its pixels. */
        internal fun blackedOut(png: ByteArray, hidden: List<Area>): ByteArray {
            if (hidden.isEmpty()) return png
            val decoded = BitmapFactory.decodeByteArray(png, 0, png.size) ?: error("the picture could not be read")
            val bitmap = decoded.copy(Bitmap.Config.ARGB_8888, true).also { decoded.recycle() }
            try {
                val canvas = Canvas(bitmap)
                val paint = Paint().apply { color = Color.BLACK }
                for (area in hidden) {
                    canvas.drawRect(
                        area.x.toFloat(),
                        area.y.toFloat(),
                        (area.x + area.width).toFloat(),
                        (area.y + area.height).toFloat(),
                        paint,
                    )
                }
                return ByteArrayOutputStream().use { out ->
                    check(bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)) { "the picture could not be written" }
                    out.toByteArray()
                }
            } finally {
                bitmap.recycle()
            }
        }
    }
}

/** A picture of a chat's, shown over the app. */
class ShownFile(val name: String, val bytes: ByteArray, val file: File)
