package sh.amux.features

import sh.amux.appcore.Picked

/**
 * What the composer's `+` attach menu offers.
 */
enum class AttachChoice {
    Photo,
    File,
}

/** What only the app around the chat can do for its composer. */
class ComposerPlatform(
    /** Has the person pick photos or files, and hands over what they picked. */
    val pick: (AttachChoice, picked: (List<Picked>) -> Unit) -> Unit = { _, _ -> },
    /** The system's settings for this app, where the microphone is allowed again. */
    val dictationSettings: () -> Unit = {},
)
