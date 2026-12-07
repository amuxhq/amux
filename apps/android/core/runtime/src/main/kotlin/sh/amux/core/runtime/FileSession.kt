package sh.amux.core.runtime

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage

/** A file off an agent's host, as far as it has been read. */
data class FileSessionState(
    /** The file as it was last read; null until a read lands. */
    val page: FilePage? = null,
    val reading: Boolean = false,
    /** Why the last read failed, in the host's words; the page read before it stays. */
    val failure: String? = null,
)

/**
 * One file an agent named, read off its host when its page opens and again
 * only when the person asks. Nothing is kept past the page, so a file is
 * never shown as it was in an earlier look.
 *
 * Reads run in [scope], the page's own: one still on its way goes with it.
 * Called on the main thread.
 */
class FileSession(
    val link: FileLink,
    private val scope: CoroutineScope,
) {
    private val _state = MutableStateFlow(FileSessionState())
    val state: StateFlow<FileSessionState> = _state.asStateFlow()

    private var latest: Job? = null

    /** Reads the file through [chat]. A read asked for again replaces the one on its way. */
    fun read(chat: ChatModel): Job {
        latest?.cancel()
        _state.value = _state.value.copy(reading = true, failure = null)
        return scope.launch {
            val read = chat.readFile(link)
            _state.value = read.fold(
                onSuccess = { FileSessionState(page = it) },
                onFailure = { _state.value.copy(reading = false, failure = it.failureDescription) },
            )
        }.also { latest = it }
    }
}
