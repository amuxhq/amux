package sh.amux.core.runtime

import sh.amux.appvalues.AccountReply
import sh.amux.appvalues.AccountRequest
import sh.amux.appvalues.ActOutcome
import sh.amux.appvalues.ActResult
import sh.amux.wire.AgentNameProblem
import sh.amux.uiview.ActivityView
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AskEvent
import sh.amux.uiview.AskSpec
import sh.amux.uiview.AskTransition
import sh.amux.appvalues.Bearer
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey
import sh.amux.wire.Catalogue
import sh.amux.uiview.CommandMatch
import sh.amux.appvalues.CommandOutcome
import sh.amux.uiview.CommandView
import sh.amux.uistate.DeleteWarning
import sh.amux.appvalues.Directories
import sh.amux.uiview.FilePage
import sh.amux.uiview.FormField
import sh.amux.uiview.FormProblem
import sh.amux.uiview.FormValue
import sh.amux.uiview.HighlightedCode
import sh.amux.appvalues.MachineSettings
import sh.amux.uiview.NewAgentChoices
import sh.amux.uiview.NewAgentPick
import sh.amux.appvalues.OnboardingState
import sh.amux.uiview.Overview
import sh.amux.appvalues.PageFile
import sh.amux.appvalues.PageOutcome
import sh.amux.appvalues.PairingWindowView
import sh.amux.uiview.PatchHunk
import sh.amux.appvalues.PendingPair
import sh.amux.appvalues.PreviewProxy
import sh.amux.appvalues.ProfileView
import sh.amux.appvalues.PurchaseSource
import sh.amux.appvalues.ReportSent
import sh.amux.uiview.ResetRedeemed
import sh.amux.appvalues.ReviewOutcome
import sh.amux.uiview.ReviewPage
import sh.amux.appvalues.Roster
import sh.amux.appvalues.SendOutcome
import sh.amux.appvalues.TerminalOutcome
import sh.amux.uiview.SettingsView
import sh.amux.uiview.TypedAddress
import sh.amux.appvalues.SignInOfferOutcome
import sh.amux.appvalues.StartOutcome

/** Why the embedded Rust library did not do what it was asked, in its own words. */
class RuntimeFailure(val description: String) : Exception(description) {
    override fun equals(other: Any?): Boolean =
        this === other || (other is RuntimeFailure && description == other.description)

    override fun hashCode(): Int = description.hashCode()

    override fun toString(): String = "RuntimeFailure($description)"
}

val Throwable.failureDescription: String
    get() = when (this) {
        is RuntimeFailure -> description
        is BridgeException -> detail
        else -> message ?: toString()
    }

/** A moment of the app's life the embedded runtime is told of. */
typealias Lifecycle = sh.amux.appvalues.Lifecycle

/**
 * Typed UniFFI stateless calls and [ActResult] extractors.
 */
object Bridge {
    const val STOPPED_REASON: String = "the runtime has stopped"
    private const val UNEXPECTED_REASON: String = "the runtime answered what this build cannot read"

    val version: String
        get() = sh.amux.bridge.version()

    val bytesReceived: ULong
        get() = sh.amux.bridge.bytesReceived()

    val attachmentLimit: Long
        get() = sh.amux.bridge.attachmentLimit().toLong()

    fun agentNameProblem(name: String): AgentNameProblem? =
        sh.amux.bridge.agentNameProblem(name = name)

    fun newAgentSettings(catalogue: Catalogue, chosen: NewAgentChoices): SettingsView =
        sh.amux.bridge.newAgentSettings(catalogue = catalogue, chosen = chosen)

    fun newAgentPick(
        catalogue: Catalogue,
        chosen: NewAgentChoices,
        pick: NewAgentPick,
    ): NewAgentChoices =
        sh.amux.bridge.newAgentPick(catalogue = catalogue, chosen = chosen, pick = pick)

    fun formProblems(fields: List<FormField>, values: List<FormValue>): List<FormProblem> =
        sh.amux.bridge.formProblems(fields = fields, values = values)

    fun askInit(
        spec: AskSpec,
        kept: AskDraft?,
        preselectRecommended: Boolean = false,
    ): AskTransition =
        sh.amux.bridge.askInit(
            spec = spec,
            kept = kept,
            preselectRecommended = preselectRecommended,
        )

    fun askReduce(spec: AskSpec, draft: AskDraft, event: AskEvent): AskTransition =
        sh.amux.bridge.askReduce(spec = spec, draft = draft, event = event)

    fun commandMatches(commands: List<CommandView>, draft: String): List<CommandMatch> =
        sh.amux.bridge.commandMatches(commands = commands, draft = draft)

    fun highlightBlock(code: String, info: String, streaming: Boolean): HighlightedCode =
        sh.amux.appvalues.highlightBlock(code = code, info = info, streaming = streaming)

    fun highlightPatch(path: String, hunks: List<PatchHunk>): HighlightedCode =
        sh.amux.appvalues.highlightPatch(path = path, hunks = hunks)

    fun highlightFile(path: String, text: String): HighlightedCode =
        sh.amux.appvalues.highlightFile(path = path, text = text)

    fun pastesAsAttachment(pasted: String): Boolean =
        sh.amux.bridge.pastesAsAttachment(pasted = pasted)

    /** [draft] with [words] quoted at its end, as every client quotes a reply. */
    fun quoteReply(draft: String, words: String): String =
        sh.amux.bridge.quoteReply(draft = draft, words = words)

    fun account(request: AccountRequest): AccountReply =
        sh.amux.bridge.accountRequest(request = request)

    fun subscriptionsPage(source: PurchaseSource): String? =
        sh.amux.bridge.subscriptionsPage(source = source)

    // --- Previews ------------------------------------------------------------

    /**
     * The address a chat link opens at in the preview named [name] (a name
     * under `.localhost`), when the link means the agent's machine; null
     * for any other link.
     */
    fun previewLink(url: String, name: String): String? =
        sh.amux.bridge.previewLink(url = url, name = name)

    /** What a person typed into a preview's address field: open it there, or in the system's browser; null for nothing. */
    fun typedAddress(typed: String, name: String): TypedAddress? =
        sh.amux.bridge.typedAddress(typed = typed, name = name)

    /** A preview's address as its address field shows it: the workspace's name read as `localhost`. */
    fun shownAddress(url: String, name: String): String =
        sh.amux.bridge.shownAddress(url = url, name = name)

    /** The address an `.html` file at [path], absolute on the agent's device, opens at under [base]. */
    fun pageUrl(base: String, path: String): String =
        sh.amux.bridge.pageUrl(base = base, path = path)

    /** The absolute path on the agent's device a page's request names, from its URL's path. */
    fun pagePath(urlPath: String): String? =
        sh.amux.bridge.pagePath(urlPath = urlPath)

    /** Whether any preview has a connection open. */
    fun previewsLive(): Boolean = sh.amux.bridge.previewsLive()

    /** Whether a file link opens as a page rather than as source: an `.html` file with no line named. */
    fun opensAsPage(link: sh.amux.uiview.FileLink): Boolean =
        sh.amux.bridge.opensAsPage(link = link)

    /** [path], as an agent started in [folder] wrote it, as its device reads it. */
    fun filePath(folder: String, path: String): String =
        sh.amux.uiview.filePath(folder = folder, path = path)

    // --- Typed ActResult extractors ----------------------------------------

    internal fun failure(error: Throwable, otherwise: String? = null): RuntimeFailure =
        when (error) {
            is RuntimeFailure -> error
            is BridgeException -> RuntimeFailure(error.detail)
            else -> RuntimeFailure(otherwise ?: error.message ?: error.toString())
        }

    internal fun expectUnit(result: ActResult): Result<Unit> = when (result) {
        is ActResult.Unit -> Result.success(Unit)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectText(result: ActResult): Result<String> = when (result) {
        is ActResult.Text -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectBytes(result: ActResult): Result<ByteKey> = when (result) {
        is ActResult.Bytes -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectStrings(result: ActResult): Result<List<String>> = when (result) {
        is ActResult.Strings -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectProfile(result: ActResult): Result<ProfileView> = when (result) {
        is ActResult.Profile -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectBearer(result: ActResult): Result<Bearer> = when (result) {
        is ActResult.Bearer -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectSettings(result: ActResult): Result<MachineSettings> = when (result) {
        is ActResult.Settings -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectPendingPair(result: ActResult): Result<PendingPair> = when (result) {
        is ActResult.PendingPair -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectSignInOfferOutcome(result: ActResult): Result<SignInOfferOutcome> = when (result) {
        is ActResult.SignInOfferOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectOnboarding(result: ActResult): Result<OnboardingState> = when (result) {
        is ActResult.Onboarding -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectPairingWindow(result: ActResult): Result<PairingWindowView> = when (result) {
        is ActResult.PairingWindow -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectActivity(result: ActResult): Result<ActivityView> = when (result) {
        is ActResult.Activity -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectResetRedeemed(result: ActResult): Result<ResetRedeemed> = when (result) {
        is ActResult.ResetRedeemed -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectRoster(result: ActResult): Result<Roster> = when (result) {
        is ActResult.Roster -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectStarted(result: ActResult): Result<StartOutcome> = when (result) {
        is ActResult.Started -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectDirectories(result: ActResult): Result<Directories> = when (result) {
        is ActResult.Directories -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectDeleteWarning(result: ActResult): Result<DeleteWarning?> = when (result) {
        is ActResult.DeleteWarning -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectCatalogue(result: ActResult): Result<Catalogue> = when (result) {
        is ActResult.Catalogue -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectReportSent(result: ActResult): Result<ReportSent> = when (result) {
        is ActResult.ReportSent -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectSendOutcome(result: ActResult): Result<SendOutcome> = when (result) {
        is ActResult.SendOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectOptionalSendOutcome(result: ActResult): Result<SendOutcome?> = when (result) {
        is ActResult.OptionalSendOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectCommandOutcome(result: ActResult): Result<CommandOutcome> = when (result) {
        is ActResult.CommandOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectActOutcome(result: ActResult): Result<ActOutcome> = when (result) {
        is ActResult.ActOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectPageOutcome(result: ActResult): Result<PageOutcome> = when (result) {
        is ActResult.PageOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectOverview(result: ActResult): Result<Overview> = when (result) {
        is ActResult.Overview -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectPreview(result: ActResult): Result<PreviewProxy> = when (result) {
        is ActResult.Preview -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectPageFile(result: ActResult): Result<PageFile> = when (result) {
        is ActResult.PageFile -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectFile(result: ActResult): Result<FilePage> = when (result) {
        is ActResult.File -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectReviewOutcome(result: ActResult): Result<ReviewOutcome> = when (result) {
        is ActResult.ReviewOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectReviewPage(result: ActResult): Result<ReviewPage?> = when (result) {
        is ActResult.ReviewPage -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectTerminalOutcome(result: ActResult): Result<TerminalOutcome> = when (result) {
        is ActResult.TerminalOutcome -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }

    internal fun expectBlobRef(result: ActResult): Result<BlobRef> = when (result) {
        is ActResult.BlobRef -> Result.success(result.v1)
        is ActResult.Err -> Result.failure(RuntimeFailure(result.v1))
        else -> Result.failure(RuntimeFailure(UNEXPECTED_REASON))
    }
}
