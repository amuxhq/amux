package sh.amux.shell

import sh.amux.core.runtime.ListingState
import sh.amux.core.runtime.NewAgentState
import sh.amux.core.runtime.OfferState
import sh.amux.features.NewAgentListingUi
import sh.amux.features.NewAgentOfferUi
import sh.amux.features.NewAgentScreenState
import sh.amux.words.name

/** Pure mapper from the new-agent store to the New Agent screen's state. */
object NewAgentMappers {
    fun toNewAgentScreenState(
        state: NewAgentState,
    ): NewAgentScreenState = NewAgentScreenState(
        hosts = state.hosts,
        selectedHostId = state.machine?.bytes,
        provider = state.provider,
        availableProviders = state.availableProviders,
        offer = when (val offer = state.offer) {
            is OfferState.Offered ->
                if (offer.catalogue.models.isEmpty()) NewAgentOfferUi.OwnModel else NewAgentOfferUi.Offered
            OfferState.Unavailable -> NewAgentOfferUi.Unavailable
            OfferState.Asking, null -> NewAgentOfferUi.Asking
        },
        settings = state.settings,
        listing = when (state.listing) {
            ListingState.None -> NewAgentListingUi.None
            ListingState.Asking -> NewAgentListingUi.Asking
            ListingState.Ready -> NewAgentListingUi.Ready
            ListingState.Unavailable -> NewAgentListingUi.Unavailable
        },
        repositories = state.repositories,
        recent = state.recent,
        history = state.history,
        directory = state.directory,
        query = state.query,
        typedPath = state.typed,
        browsing = state.browsing,
        newWorktree = state.newWorktree,
        name = state.name,
        nameProblem = state.nameProblem,
        starting = state.starting,
        failure = state.failure,
        message = state.message,
        messageEdits = state.messageEdits,
        files = state.files,
        refusal = state.refusal,
        outsideChats = state.outsideChats,
        continues = state.continues,
    )

}
