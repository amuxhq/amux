package sh.amux.testsupport

import sh.amux.appvalues.Draft
import sh.amux.appvalues.DraftAttachment
import sh.amux.appvalues.DraftPart
import sh.amux.appvalues.TerminalAttachment
import sh.amux.appvalues.TerminalControlKey
import sh.amux.appvalues.TerminalCursorShape
import sh.amux.appvalues.TerminalCursorView
import sh.amux.appvalues.TerminalHeader
import sh.amux.appvalues.TerminalItem
import sh.amux.appvalues.TerminalLine
import sh.amux.appvalues.TerminalLink
import sh.amux.appvalues.TerminalLinkKind
import sh.amux.appvalues.TerminalMarkView
import sh.amux.appvalues.TerminalPoint
import sh.amux.appvalues.TerminalRowKey
import sh.amux.appvalues.TerminalRunState
import sh.amux.appvalues.TerminalSelection
import sh.amux.features.TerminalScreenState
import sh.amux.uiformat.AttachmentView
import sh.amux.uiformat.Markdown
import sh.amux.uiformat.ProsePart
import sh.amux.appcore.Row
import sh.amux.appcore.RowKind
import sh.amux.uiformat.TerminalCard
import sh.amux.uiformat.TerminalInk
import sh.amux.uiformat.TerminalSpan
import sh.amux.uiformat.TerminalUnderlineStyle

/**
 * Terminals standing still, for the storybook: each line is written as a
 * program writes it, its colours in SGR codes, and becomes the spans the
 * runtime would hand over.
 */
internal object TerminalStory {
    private const val COLS = 48

    /** History above each screen, so a mark's row is not its line. */
    private const val SCROLLBACK = 120

    private val Sgr = Regex("\u001B\\[([0-9;:]*)m")

    private val blank = TerminalSpan(
        text = "",
        cells = 0u,
        column = 0u,
        fg = TerminalInk.Default,
        bg = TerminalInk.Default,
        bold = false,
        italic = false,
        faint = false,
        inverse = false,
        invisible = false,
        strikethrough = false,
        underline = TerminalUnderlineStyle.NONE,
        underlineColor = TerminalInk.Default,
    )

    private val shellKeys = listOf(
        TerminalRowKey.TAB, TerminalRowKey.RIGHT, TerminalRowKey.UP, TerminalRowKey.CONTROL_C,
        TerminalRowKey.ESCAPE, TerminalRowKey.CONTROL, TerminalRowKey.KEYBOARD,
    )
    private val programKeys = listOf(
        TerminalRowKey.QUIT, TerminalRowKey.SPACE, TerminalRowKey.UP, TerminalRowKey.DOWN,
        TerminalRowKey.ESCAPE, TerminalRowKey.CONTROL, TerminalRowKey.KEYBOARD,
    )

    /** A prompt waiting after a command that went well, the shell suggesting the next one. */
    val idle = still(
        item("zsh", last = "8 files changed, 412 insertions(+)"),
        mark("git status -sb", 0, 180),
        prompt("git status -sb"),
        "## ${green("main")}...${red("origin/main")} [ahead ${green("3")}]",
        " ${red("M")} crates/node/src/lease.rs",
        " ${red("M")} docs/LINKS.md",
        "${red("??")} crates/link/src/backoff.rs",
        mark("git diff --stat", 0, 92),
        prompt("git diff --stat"),
        " crates/node/src/lease.rs | 28 ${green("+++++++")}${red("----")}",
        " docs/LINKS.md            |  6 ${green("++")}",
        " 2 files changed, 23 insertions, 11 deletions",
        mark(null),
        prompt("git commit -am $GREY'Keep a lapsed lease'$END"),
        cursor = 27,
    )

    /** A command under way. */
    val running = still(
        item("cargo", TerminalRunState.RUNNING, command = "cargo test --workspace"),
        mark("cargo test --workspace"),
        prompt("cargo test --workspace"),
        "   ${done("Compiling")} wire v0.10.6",
        "   ${done("Compiling")} link v0.10.6",
        "   ${done("Compiling")} node v0.10.6",
        "    ${done("Building")} [=============>    ] 412/506: node",
    )

    /** Commands one after another, the second of which failed. */
    val failed = still(
        item("zsh", exit = 101, last = "test result: FAILED. 11 passed; 1 failed"),
        mark("ls crates", 0, 12),
        prompt("ls crates"),
        "${blue("app-runtime")}  ${blue("client")}  ${blue("link")}  ${blue("node")}  ${blue("wire")}",
        mark("cargo test -p link", 101, 42_000),
        prompt("cargo test -p link"),
        bold("running 12 tests"),
        "test a_lapsed_lease_closes ... ${green("ok")}",
        "test a_dial_is_refused_once ... ${green("ok")}",
        "test backoff_resets_on_success ... ${red("FAILED")}",
        "",
        bold("failures:"),
        "",
        "---- backoff_resets_on_success stdout ----",
        "thread panicked at link/tests/dial.rs:212:5",
        "assertion `left == right` failed",
        "  left: 8s",
        " right: 250ms",
        "",
        "test result: ${red("FAILED")}. 11 passed; 1 failed",
        mark(null),
        prompt(""),
        links = mapOf(11 to TerminalLink(19u, 25u, "link/tests/dial.rs", TerminalLinkKind.PATH, 212u)),
    )

    val exited = still(
        item("zsh", TerminalRunState.EXITED, exit = 0),
        mark("exit"),
        prompt("exit"),
        cursor = null,
    ).let { it.copy(header = it.header?.copy(exited = true, exitCode = 0)) }

    /** The same test run at the size of the Mac it was opened on last. */
    val sizedElsewhere = still(
        item("cargo", TerminalRunState.RUNNING, command = "cargo test --workspace"),
        mark("cargo test --workspace"),
        prompt("cargo test --workspace"),
        "   ${done("Compiling")} wire v0.10.6 (/Users/ada/src/amux/crates/wire)",
        "   ${done("Compiling")} link v0.10.6 (/Users/ada/src/amux/crates/link)",
        "    ${done("Building")} [====================>     ] 412/506: node, link",
        cols = 84,
    ).let { it.copy(header = it.header?.copy(sizedHere = false, sizedFor = "Ada’s MacBook", views = 2u)) }

    /** The last screen while the device it runs on is out of reach. */
    val reconnecting = failed.copy(header = failed.header?.copy(connected = false))

    /** A program that draws the whole screen in box-drawing characters. */
    val fullScreen: TerminalScreenState = run {
        val left = 17
        val right = COLS - left - 3
        fun pair(a: String, b: String) = "│${pad(a, left)}│${pad(b, right)}│"
        val lines = buildList {
            add("╭─${bold("Branches")}${"─".repeat(left - 9)}┬─${bold("main")}${"─".repeat(right - 5)}╮")
            add(pair("$INVERSE main            $END", "${yellow("●")} 33da5bf Restart into an"))
            add(pair("  ${green("✓")} backoff", "│ update once idle"))
            add(pair("  relay-lease", "${yellow("●")} 901750a Make markdown"))
            add(pair("  fix/launch", "│╲ read well"))
            add(pair("", "│ ${yellow("●")} 29f14ac Say how a turn"))
            add(pair("${FAINT}stash (2)$END", "│╱ ended"))
            repeat(18) { add(pair("", "")) }
            add("├${"─".repeat(left)}┴${"─".repeat(right)}┤")
            add("│${pad("${blue("CPU")} ▁▂▃▅▇█▆▄▃▂  ${blue("MEM")} ███████▌    ░░▒▒▓▓", COLS - 2)}│")
            add("╰${"─".repeat(COLS - 2)}╯")
            add(" $INVERSE q $END quit  $INVERSE ↑↓ $END move  $INVERSE ⏎ $END checkout")
        }
        val state = still(
            item("lazygit", TerminalRunState.RUNNING, command = "lazygit"),
            *lines.toTypedArray(),
            cursor = null,
            scrollback = 0,
        )
        state.copy(header = state.header?.copy(altScreen = true, mouse = true, keys = programKeys))
    }

    /** Every way a cell is drawn, and the named colours. */
    val everything = still(
        item("zsh"),
        *Array(4) { row -> (0..3).joinToString("") { n -> val c = row * 4 + n; "${ink(c)} colour $c$END" + if (c < 10) "  " else " " } },
        (0..15).joinToString("") { "${ground(it)}  $END" },
        (16..63).joinToString("") { "${ground(it)} $END" },
        (64..111).joinToString("") { "${ground(it)} $END" },
        (232..255).joinToString("") { "${ground(it)}  $END" },
        "",
        "${bold("bold")}  ${ESC}3mitalic$END  ${ESC}1;3mboth$END  ${FAINT}faint$END  ${INVERSE}inverse$END",
        "${ESC}4msingle$END  ${ESC}4:2mdouble$END  ${ESC}4:3mcurly$END  ${ESC}4:4mdotted$END  ${ESC}4:5mdashed$END",
        "${ESC}9mstruck$END  wide: 日本語 한국어 🚀 ok",
        "${ESC}38;2;255;255;150mhard-coded pale yellow$END",
        "${ESC}38;2;20;20;60mhard-coded navy$END",
        "${ESC}44;30m ~/src/site ${ESC}42;34m${ESC}30m main $END${ESC}32m$END   ",
        "",
        "┌─┬─┐ ╔═╦═╗ ┏━┳━┓ ╭─╮ ╒═╤═╕ ╓─╥─╖ ┄┄┄ ╱╲╳",
        "│ │ │ ║ ║ ║ ┃ ┃ ┃ │ │ │ │ │ ║ ║ ║ ┆ ┆ ╎ ┊",
        "├─┼─┤ ╠═╬═╣ ┣━╋━┫ ╰─╯ ╞═╪═╡ ╟─╫─╢ ▀▄█▌▐░▒▓",
        "└─┴─┘ ╚═╩═╝ ┗━┻━┛     ╘═╧═╛ ╙─╨─╜ ▖▗▘▙▚▛▜▝▞▟",
        "┍┎┑┒┕┖┙┚┝┞┟┠┡┢┥┦┧┨┩┪┭┮┯┰┱┲┵┶┷┸┹┺┽┾┿╀╁╂╃╄╅╆╇╈╉╊",
        "▁▂▃▄▅▆▇█▉▊▋▌▍▎▏▔▕ ╴╵╶╷╸╹╺╻╼╽╾╿",
        scrollback = 0,
    )

    val controlArmed = idle.copy(header = idle.header?.copy(control = TerminalControlKey.ARMED))
    val controlLocked = idle.copy(header = idle.header?.copy(control = TerminalControlKey.LOCKED))

    /** A pager: no boxes, the keys that page through it. */
    val pager: TerminalScreenState = run {
        val state = still(
            item("git", TerminalRunState.RUNNING, command = "git log"),
            yellow("commit 33da5bf2f1c0"),
            "Author: Ada <ada@example.com>",
            "Date:   Thu Dec 10 18:20:11 2026 +0100",
            "",
            "    Keep a lapsed lease on a direct path",
            "",
            "    The relay's lease says who pays for a relayed",
            "    path; one that went direct needs none.",
            "",
            yellow("commit 901750a32ab4"),
            "Author: Ada <ada@example.com>",
            "Date:   Thu Dec 10 16:02:47 2026 +0100",
            "",
            "    Reset a dial's backoff once it succeeds",
            "$INVERSE:$END",
            scrollback = 0,
        )
        state.copy(header = state.header?.copy(altScreen = true, keys = programKeys))
    }

    /** The test's failure held from its first line to its last. */
    val selection = TerminalSelection(
        start = TerminalPoint(row = (SCROLLBACK + 12).toULong(), column = 0u),
        end = TerminalPoint(row = (SCROLLBACK + 14).toULong(), column = 12u),
    )

    val terminals = listOf(
        item("zsh", exit = 101, last = "test result: FAILED. 11 passed; 1 failed"),
        item("npm", TerminalRunState.RUNNING, command = "npm run dev", last = "  Local: http://localhost:5173/", id = "b2"),
        item("docs", last = "", id = "c3"),
        item("zsh", TerminalRunState.EXITED, exit = 0, last = "logout", id = "d4"),
    )

    const val CARD_ROW: String = "t01"

    private val output = """
        running 12 tests
        test a_lapsed_lease_closes ... ok
        test a_dial_is_refused_once ... ok
        test backoff_resets_on_success ... FAILED

        failures:

        ---- backoff_resets_on_success stdout ----
        thread panicked at crates/link/tests/dial.rs:212:5
        assertion `left == right` failed
          left: 8s
         right: 250ms

        test result: FAILED. 11 passed; 1 failed
    """.trimIndent() + "\n"

    private fun card(command: String, exit: Int?, took: ULong?, tail: List<String>) = TerminalCard(
        name = "cargo-output.txt",
        command = command,
        exitCode = exit,
        durationMs = took,
        cwd = "/Users/ada/src/amux",
        text = output,
        file = null,
        tail = tail.map(::spans),
    )

    /** A failed command sent to the agent, and rows of a screen sent after it. */
    fun messages(): List<Row> = listOf(
        ScriptedChat.row(
            CARD_ROW,
            1,
            RowKind.Prompt(
                text = listOf(
                    words("This started after the relay change:\n"),
                    ProsePart.Attachment(
                        AttachmentView.Terminal(
                            card(
                                "cargo test -p link",
                                101,
                                42_000uL,
                                listOf(
                                    "test backoff_resets_on_success ... ${red("FAILED")}",
                                    "",
                                    "assertion `left == right` failed",
                                    "  left: 8s",
                                    " right: 250ms",
                                    "",
                                    "test result: ${red("FAILED")}. 11 passed; 1 failed",
                                ),
                            ),
                        ),
                    ),
                    words("\nWhy does the backoff not reset?"),
                ),
                steered = false,
            ),
        ),
        ScriptedChat.row(
            "t02",
            2,
            RowKind.Prose(
                text = listOf(ProsePart.Text(plainMarkdown("A dial that succeeds leaves its attempts counted, so the next one starts from 8 s."))),
                streaming = false,
                workingNote = false,
            ),
        ),
        ScriptedChat.row(
            "t03",
            3,
            RowKind.Prompt(
                text = listOf(
                    ProsePart.Attachment(
                        AttachmentView.Terminal(
                            card("", null, null, listOf("   ${done("Compiling")} link v0.10.6", "    ${done("Finished")} in 4.21s"))
                                .copy(name = "terminal-output.txt"),
                        ),
                    ),
                ),
                steered = false,
            ),
        ),
    )

    /** A draft with a command's output among its words. */
    fun draft(): Draft = Draft(
        parts = listOf(
            DraftPart.Text("Why does "),
            DraftPart.Attachment(
                DraftAttachment.Terminal(
                    TerminalAttachment(
                        name = "cargo-output.txt",
                        command = "cargo test -p link",
                        exitCode = 101,
                        text = output,
                        file = null,
                        card = ByteArray(0),
                    ),
                ),
            ),
            DraftPart.Text(" fail?"),
        ),
    )

    private fun words(said: String): ProsePart =
        ProsePart.Text(Markdown(source = said, blocks = plainMarkdown(said.trim()).blocks))

    // --- Writing them -----------------------------------------------------

    private const val ESC = "\u001B["
    private const val END = "\u001B[0m"
    private const val GREY = "\u001B[90m"
    private const val FAINT = "\u001B[2m"
    private const val INVERSE = "\u001B[7m"

    private fun red(text: String) = "${ESC}31m$text$END"
    private fun green(text: String) = "${ESC}32m$text$END"
    private fun yellow(text: String) = "${ESC}33m$text$END"
    private fun blue(text: String) = "${ESC}34m$text$END"
    private fun bold(text: String) = "${ESC}1m$text$END"
    private fun done(text: String) = "${ESC}1;32m$text$END"
    private fun ink(index: Int) = "${ESC}38;5;${index}m"
    private fun ground(index: Int) = "${ESC}48;5;${index}m"
    private fun prompt(command: String) = "${ESC}1;34mamux$END ${ESC}35mmain$END ${ESC}32m❯$END $command"

    private fun pad(text: String, width: Int): String =
        text + " ".repeat((width - text.replace(Sgr, "").length).coerceAtLeast(0))

    /** A line standing for the mark on the one after it. */
    private fun mark(command: String?, exit: Int? = null, ms: Long? = null): String =
        listOf("", command.orEmpty(), exit?.toString().orEmpty(), ms?.toString().orEmpty()).joinToString("\u0000")

    private fun item(
        name: String,
        state: TerminalRunState = TerminalRunState.PROMPT,
        command: String = "",
        exit: Int? = null,
        last: String = "",
        id: String = "a1",
    ) = TerminalItem(
        id = id,
        name = name,
        state = state,
        command = command,
        exitCode = exit,
        lastLine = last,
        cwd = "/Users/ada/src/amux",
        views = 1u,
        runningSinceMs = 0uL,
        usedAtMs = 0uL,
    )

    /** A screen of [text], its cursor at the last line's end, or at column [cursor] of it, or nowhere with null. */
    private fun still(
        item: TerminalItem,
        vararg text: String,
        cols: Int = COLS,
        cursor: Int? = -1,
        scrollback: Int = SCROLLBACK,
        links: Map<Int, TerminalLink> = emptyMap(),
    ): TerminalScreenState {
        val lines = mutableListOf<TerminalLine>()
        var pending: TerminalMarkView? = null
        for (raw in text) {
            if (raw.startsWith('\u0000')) {
                val (command, exit, ms) = raw.drop(1).split('\u0000')
                pending = TerminalMarkView(
                    command = command,
                    exitCode = exit.toIntOrNull(),
                    durationMs = ms.toULongOrNull(),
                    row = (scrollback + lines.size).toULong(),
                )
                continue
            }
            val link = links[lines.size]
            lines += TerminalLine(spans = spans(raw), wrapped = false, mark = pending, links = listOfNotNull(link))
            pending = null
        }
        val rows = maxOf(44, lines.size)
        val filled = lines.last().spans.lastOrNull()?.let { it.column + it.cells } ?: 0u
        val at = cursor?.let {
            TerminalCursorView(
                column = if (it < 0) filled else it.toUInt(),
                line = (lines.size - 1).toUInt(),
                shape = TerminalCursorShape.BLOCK,
                blinking = false,
            )
        }
        while (lines.size < rows) lines += TerminalLine(emptyList(), wrapped = false, mark = null, links = emptyList())
        return TerminalScreenState(
            header = TerminalHeader(
                id = item.id,
                item = item,
                cols = cols.toUInt(),
                rows = rows.toUInt(),
                cursor = at,
                title = "",
                altScreen = false,
                mouse = false,
                password = false,
                bracketedPaste = true,
                sizedHere = true,
                sizedFor = "",
                views = 1u,
                scrollback = scrollback.toULong(),
                connected = true,
                exited = false,
                exitCode = null,
                finished = false,
                keys = shellKeys,
                control = TerminalControlKey.OFF,
            ),
            lines = lines,
            terminals = listOf(item),
        )
    }

    /** A line's text and SGR codes as spans: runs of narrow characters in one style, each wide one alone. */
    private fun spans(raw: String): List<TerminalSpan> {
        val out = mutableListOf<TerminalSpan>()
        var style = blank
        var column = 0u
        var at = 0
        while (at < raw.length) {
            val code = Sgr.matchAt(raw, at)
            if (code != null) {
                style = style.restyled(code.groupValues[1])
                at = code.range.last + 1
                continue
            }
            val point = raw.codePointAt(at)
            val text = String(Character.toChars(point))
            at += text.length
            val wide = point in 0x1100..0x115F || point in 0x2E80..0xD7A3 || point >= 0x1F300
            val last = out.lastOrNull()
            val joins = !wide && last != null && last.cells.toInt() == last.text.length &&
                last.copy(text = "", cells = 0u, column = 0u) == style
            if (joins) {
                out[out.lastIndex] = last!!.copy(text = last.text + text, cells = last.cells + 1u)
            } else {
                out += style.copy(text = text, cells = if (wide) 2u else 1u, column = column)
            }
            column += if (wide) 2u else 1u
        }
        return out
    }

    private fun TerminalSpan.restyled(codes: String): TerminalSpan {
        var span = this
        val parts = codes.split(';')
        var at = 0
        while (at < parts.size) {
            val part = parts[at]
            if (part.startsWith("4:")) {
                span = span.copy(underline = TerminalUnderlineStyle.entries[part.drop(2).toInt()])
                at += 1
                continue
            }
            when (val n = part.toIntOrNull() ?: 0) {
                0 -> span = blank
                1 -> span = span.copy(bold = true)
                2 -> span = span.copy(faint = true)
                3 -> span = span.copy(italic = true)
                4 -> span = span.copy(underline = TerminalUnderlineStyle.SINGLE)
                7 -> span = span.copy(inverse = true)
                9 -> span = span.copy(strikethrough = true)
                in 30..37 -> span = span.copy(fg = TerminalInk.Palette((n - 30).toUByte()))
                in 40..47 -> span = span.copy(bg = TerminalInk.Palette((n - 40).toUByte()))
                in 90..97 -> span = span.copy(fg = TerminalInk.Palette((n - 82).toUByte()))
                38, 48 -> {
                    val numbers = parts.drop(at + 1).map { it.toInt() }
                    val ink = if (numbers[0] == 5) {
                        TerminalInk.Palette(numbers[1].toUByte())
                    } else {
                        TerminalInk.Rgb(numbers[1].toUByte(), numbers[2].toUByte(), numbers[3].toUByte())
                    }
                    span = if (n == 38) span.copy(fg = ink) else span.copy(bg = ink)
                    at += if (numbers[0] == 5) 2 else 4
                }
            }
            at += 1
        }
        return span
    }
}
