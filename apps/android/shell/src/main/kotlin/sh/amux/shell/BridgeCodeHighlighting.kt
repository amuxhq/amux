package sh.amux.shell

import sh.amux.core.runtime.Bridge
import sh.amux.features.CodeHighlighting
import sh.amux.values.HighlightedCode
import sh.amux.values.StatelessRequest

/**
 * Code coloured by the shared view through the bridge: a markdown block and
 * an edit card's patch read with the same runs as on the other apps. Asked
 * off the main thread by [CodeHighlighting.follow]; a call the bridge cannot
 * answer draws the code plain.
 */
val BridgeCodeHighlighting: CodeHighlighting = CodeHighlighting { request ->
    val asked: StatelessRequest = when (request) {
        is CodeHighlighting.Request.Block -> StatelessRequest.HighlightBlock(
            code = request.code,
            info = request.info,
            streaming = request.streaming,
        )
        is CodeHighlighting.Request.Patch -> StatelessRequest.HighlightPatch(path = request.path, hunks = request.hunks)
    }
    Bridge.request<HighlightedCode>(asked).getOrNull()
}
