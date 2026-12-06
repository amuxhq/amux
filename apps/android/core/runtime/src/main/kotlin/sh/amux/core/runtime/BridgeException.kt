package sh.amux.core.runtime

/** Error thrown across the UniFFI bridge when the Rust runtime refuses an operation. */
typealias BridgeException = sh.amux.appvalues.BridgeException

/** The raw human-readable reason carried by a UniFFI [BridgeException]. */
val sh.amux.appvalues.BridgeException.detail: String
    get() = when (this) {
        is sh.amux.appvalues.BridgeException.Message -> this.detail
    }
