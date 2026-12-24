package sh.amux.features

import org.junit.Assert.assertEquals
import org.junit.Test
import sh.amux.appcore.SettleCuts
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.TerminalCard

class ChatWordsTest {
    @Test
    fun closeCutsNamesWhatSettlingStops() {
        assertEquals(
            "desk-1 is working and has 2 background jobs and 1 subagent.",
            ChatWords.closeCuts("desk-1", SettleCuts.WorkingAndBoth(jobs = 2u, subagents = 1u)),
        )
        assertEquals("desk-1 needs you mid-turn.", ChatWords.closeCuts("desk-1", SettleCuts.NeedsYou))
        assertEquals("desk-1 has 1 background job.", ChatWords.closeCuts("desk-1", SettleCuts.Jobs(1u)))
    }

    @Test
    fun aTerminalsOutputIsNamedByItsCommand() {
        fun chip(command: String, exit: Int?, text: String = "one\ntwo") = ChatWords.chip(
            AttachmentView.Terminal(
                TerminalCard(
                    name = "terminal-output.txt",
                    command = command,
                    exitCode = exit,
                    durationMs = null,
                    cwd = "",
                    text = text,
                    file = null,
                    tail = emptyList(),
                ),
            ),
        )

        assertEquals("$ cargo test · exit 101", chip("cargo test", 101))
        assertEquals("$ for f in *; do", chip("for f in *; do\n  echo \$f\ndone", 0))
        assertEquals("$ sleep 9", chip("sleep 9", null))
        assertEquals("terminal-output.txt · 2 lines", chip("", null))
    }
}
