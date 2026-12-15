package sh.amux.features

import sh.amux.appcore.Act
import sh.amux.appcore.OfferView

/** What pressing it asks of the core, while it is offered and can be done. */
val OfferView.act: Act?
    get() = (this as? OfferView.Ready)?.v1

/** Whether it is on screen at all: offered, or shown and not to be done just now. */
val OfferView.shown: Boolean
    get() = this !is OfferView.Hidden
