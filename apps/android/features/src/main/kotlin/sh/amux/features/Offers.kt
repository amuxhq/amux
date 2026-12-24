package sh.amux.features

import sh.amux.appcore.Act
import sh.amux.appcore.OfferView

/** What pressing it asks of the core, while it is offered and can be done. */
val OfferView.act: Act?
    get() = (this as? OfferView.Ready)?.v1
