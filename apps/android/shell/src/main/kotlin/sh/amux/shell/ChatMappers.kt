package sh.amux.shell

import sh.amux.core.runtime.DictationState

import sh.amux.core.runtime.ChatAsk
import sh.amux.core.runtime.ChatModel
import sh.amux.core.runtime.ChatPaging
import sh.amux.core.runtime.ChatUiState
import sh.amux.features.OpenedRound
import sh.amux.features.ChatOpenedAttachmentUi
import sh.amux.features.ChatPagingUi
import sh.amux.features.ChatRequestedOverlay
import sh.amux.features.ChatScreenState
import sh.amux.features.ChatSubject
import sh.amux.features.ComposerAttachmentUi
import sh.amux.uistate.AgentKey
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AttachmentView
import sh.amux.appvalues.ChatFrame
import sh.amux.appvalues.DraftAttachment
import sh.amux.uiview.FamilyHeader
import sh.amux.wire.Filing
import sh.amux.uiview.FleetRow
import sh.amux.appvalues.HostView
import sh.amux.uiview.Reach
import sh.amux.wire.RouteKind
import sh.amux.words.name

/** Pure mappers from a chat's model state and its fleet row to the chat screen's state. */
object ChatMappers {

    /**
     * Who the chat is with, from its own fleet row and, before the fleet has
     * one, from the computer it runs on: [host] and whether it is
     * [connecting].
     */
    fun toChatSubject(
        agent: AgentKey,
        fleetRow: FleetRow?,
        frame: ChatFrame?,
        host: HostView?,
        connecting: Boolean,
    ): ChatSubject {
        if (fleetRow != null) {
            val card = fleetRow.card
            return ChatSubject(
                name = frame?.name?.takeIf { it.isNotEmpty() } ?: fleetRow.name,
                host = card.host,
                directory = card.folder,
                branch = card.branch,
                reach = card.hostReach,
                connecting = connecting,
                descendants = card.descendants.toInt(),
                backgroundJobs = card.backgroundJobs.toInt(),
                closeHeld = card.closeHeld,
                filing = card.filing,
                topLevel = card.topLevel,
                native = card.native,
                key = agent,
            )
        }
        val hostView = host
        return ChatSubject(
            name = frame?.name?.takeIf { it.isNotEmpty() } ?: agent.toString(),
            host = hostView?.name.orEmpty(),
            directory = "",
            branch = null,
            reach = hostView?.reach ?: Reach.Online(RouteKind.DIRECT),
            connecting = connecting,
            filing = Filing.OPEN,
            key = agent,
        )
    }

    fun toChatScreenState(
        chat: ChatUiState,
        subject: ChatSubject,
        family: FamilyHeader?,
        keptAskDraft: AskDraft? = null,
        openedAttachment: ChatOpenedAttachmentUi? = null,
        dictationEnabled: Boolean = false,
    ): ChatScreenState {
        val composerAttachments = chat.attachments.mapIndexed { index, attachment ->
            when (attachment) {
                is DraftAttachment.Image -> ComposerAttachmentUi(
                    id = "img:$index:${attachment.v1.hash.hashCode()}",
                    view = AttachmentView.Image(attachment.v1),
                    thumbnailBytes = chat.draftImages[attachment.v1.hash],
                )
                is DraftAttachment.File -> ComposerAttachmentUi(
                    id = "file:$index:${attachment.v1.hash.hashCode()}",
                    view = AttachmentView.File(attachment.v1),
                )
                is DraftAttachment.Text -> ComposerAttachmentUi(
                    id = "text:$index:${attachment.name}",
                    view = AttachmentView.Text(
                        name = attachment.name,
                        lines = ChatModel.lines(attachment.text).toUInt(),
                        text = attachment.text,
                    ),
                )
                is DraftAttachment.Page -> ComposerAttachmentUi(
                    id = "page:$index:${attachment.v1.title}",
                    view = AttachmentView.Page(
                        title = attachment.v1.title,
                        comments = attachment.v1.comments.size.toUInt(),
                        images = attachment.v1.comments.mapNotNull { it.image },
                    ),
                )
            }
        }

        val pagingUi = when (val paging = chat.paging) {
            ChatPaging.Idle -> ChatPagingUi.Idle
            ChatPaging.Fetching -> ChatPagingUi.Fetching
            ChatPaging.Unreachable -> ChatPagingUi.Unreachable
            is ChatPaging.Failed -> ChatPagingUi.Failed(paging.reason)
        }

        val requestedOverlay = when (chat.asks) {
            is ChatAsk.Settings -> ChatRequestedOverlay.Settings
            ChatAsk.Rename -> ChatRequestedOverlay.Rename
            null -> null
        }

        return ChatScreenState(
            subject = subject,
            family = family,
            keys = chat.keys,
            empty = chat.empty,
            frame = chat.frame,
            ask = chat.ask,
            overview = chat.overview,
            overviewChangesComparison = chat.overviewChangesComparison,
            overviewChangesLoading = chat.overviewChangesLoading,
            overviewChangesError = chat.overviewChangesError,
            settings = chat.settings,
            openedAgents = chat.openedAgents,
            liveSubagents = chat.liveSubagents,
            groupStates = chat.groupStates,
            expanded = chat.expanded,
            paging = pagingUi,
            loadingHint = chat.loadingHint,
            following = chat.following,
            toNewest = chat.toNewest,
            draft = chat.draft,
            draftEdits = chat.typedEdits,
            replied = chat.replied,
            takesReplies = chat.takesReplies,
            attachments = composerAttachments,
            uploadingCount = chat.uploading,
            sending = chat.sending,
            canSend = chat.canSend,
            canResume = chat.canResume,
            notice = chat.notice,
            comparison = chat.comparison,
            comparisons = chat.comparisons,
            changes = chat.changes,
            slashMatches = chat.slashMatches,
            activitySubject = chat.activitySubject,
            landingInFeed = chat.landingInFeed,
            landingInQueue = chat.landingInQueue,
            keptAskDraft = keptAskDraft,
            requestedOverlay = requestedOverlay,
            openedAttachment = openedAttachment,
            dictationEnabled = dictationEnabled,
            dictationActive = chat.dictation.active,
            dictationSentence = chat.dictation.sentence,
            dictationDenied = chat.dictation.phase == DictationState.Phase.Denied,
            reviewChip = chat.reviewChip,
            round = chat.roundOpened?.let { OpenedRound(sent = it.sent, text = it.text) },
        )
    }
}
