package sh.amux.shell

import sh.amux.appvalues.highlightBlock
import sh.amux.appvalues.highlightFile
import sh.amux.appvalues.highlightPatch
import sh.amux.features.CodeHighlighting

/**
 * Code coloured by the shared view through the UniFFI bridge: a markdown block,
 * an edit card's patch and a file read with the same runs as on the other
 * apps. Asked off the main thread by [CodeHighlighting.follow]; a call the bridge cannot
 * answer draws the code plain.
 */
val BridgeCodeHighlighting: CodeHighlighting = CodeHighlighting { request ->
    runCatching {
        when (request) {
            is CodeHighlighting.Request.Block -> highlightBlock(
                code = request.code,
                info = request.info,
            )
            is CodeHighlighting.Request.Patch -> highlightPatch(
                path = request.path,
                hunks = request.hunks,
            )
            is CodeHighlighting.Request.File -> highlightFile(
                path = request.path,
                text = request.text,
            )
        }
    }.getOrNull()
}
