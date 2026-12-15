package sh.amux.testsupport

import sh.amux.appcore.FileCrumb
import sh.amux.appcore.FilesFound
import sh.amux.appcore.FilesProblem
import sh.amux.appcore.FolderChoice
import sh.amux.appcore.FolderChoices
import sh.amux.appcore.FolderPage
import sh.amux.appcore.FolderRow
import sh.amux.appcore.FolderRowOf
import sh.amux.appcore.FoundFile
import sh.amux.uiformat.FoundRun
import sh.amux.appcore.FoundText
import sh.amux.appcore.FoundTextLine
import sh.amux.appcore.LinesChanged
import sh.amux.appcore.Repository

/** The folders, searches and starting places the storybook shows, as the shared view would hand them over. */
object FilesStory {
    const val REPOSITORY = FileStory.FOLDER
    const val HOME = "/home/ada"

    // --- Folders -------------------------------------------------------------

    /** The top of an agent's repository, with what it changed marked. */
    val repository = folder(
        REPOSITORY, "amux", FileStory.crumbs(""), repository = true,
        rows = listOf(
            row("crates", inside = true),
            row("docs"),
            row("node_modules", ignored = true),
            row("target", ignored = true),
            row("AGENTS.md", file = 5_310),
            row("Cargo.lock", file = 182_400, changed = LinesChanged(added = 4u, removed = 1u)),
            row("Cargo.toml", file = 3_120, changed = LinesChanged(added = 1u, removed = 0u)),
            row("README.md", file = 8_802),
            row("justfile", file = 12_004),
        ),
    )

    /** A folder further in, with names longer than a phone is wide. */
    val deep = folder(
        "$REPOSITORY/crates/store/src/migrations", "migrations", FileStory.crumbs("crates/store/src/migrations"), repository = true,
        rows = listOf(
            row("fixtures-recorded-from-every-version-that-was-ever-released"),
            row("a_very_long_migration_name_that_runs_past_the_edge_of_the_phone_and_back.rs", file = 4_096, changed = LinesChanged(added = 1_248u, removed = 0u)),
            row("mod.rs", file = 912),
        ),
    )

    /** The home folder of a device, opened from its page. */
    val home = folder(
        HOME, "~", listOf(FileCrumb("~", HOME)), repository = false,
        rows = listOf(
            row("Documents", in_ = HOME),
            row("notes", in_ = HOME),
            row("src", in_ = HOME),
            row("amux", in_ = HOME, repository = true),
            row("todo.md", in_ = HOME, file = 640),
        ),
    )

    fun holding(of: FolderRowOf): FolderPage = folder(
        "$REPOSITORY/crates/link", "link", FileStory.crumbs("crates/link"), repository = true,
        rows = listOf(FolderRow(path = "$REPOSITORY/crates/link", name = "", depth = 0u, of = of, ignored = false, repository = false, changed = null, changedInside = false)),
    )

    private fun folder(path: String, name: String, crumbs: List<FileCrumb>, repository: Boolean, rows: List<FolderRow>) =
        FolderPage(asked = path, path = path, name = name, shown = name, crumbs = crumbs, repository = repository, rows = rows)

    private fun row(
        name: String,
        in_: String = REPOSITORY,
        file: Int? = null,
        ignored: Boolean = false,
        repository: Boolean = false,
        changed: LinesChanged? = null,
        inside: Boolean = false,
    ) = FolderRow(
        path = "$in_/$name",
        name = name,
        depth = 0u,
        of = if (file != null) FolderRowOf.File(size = file.toULong()) else FolderRowOf.Folder(open = false),
        ignored = ignored,
        repository = repository,
        changed = changed,
        changedInside = inside,
    )

    // --- Search --------------------------------------------------------------

    val lately = found(
        words = "",
        files = listOf(
            file("crates/store/src", "open.rs", changed = LinesChanged(added = 3u, removed = 2u)),
            file("crates/store/src", "lib.rs", changed = LinesChanged(added = 3u, removed = 0u)),
            file("", "Cargo.lock", changed = LinesChanged(added = 4u, removed = 1u)),
        ),
        lately = listOf(file("crates/link/src", "lease.rs"), file("docs", "WIRE.md")),
    )

    val matches = found(
        words = "lease",
        files = listOf(
            file("crates/link/src", "lease.rs", lit = "lease"),
            file("crates/link/tests", "lease_lapses.rs", lit = "lease"),
        ),
        filesTotal = 2,
        text = listOf(
            text("crates/link/src", "lease.rs", more = 5, lines = listOf(5 to "pub struct Lease {", 10 to "impl Lease {", 11 to "    /// Whether the lease has run out at `now`, with the grace a phone coming back is given.")),
            text("docs", "WIRE.md", more = 0, lines = listOf(88 to "A lapsed lease keeps carrying a direct path.")),
        ),
        linesTotal = 9,
    )

    val nothing = found(words = "zebra")
    val searching = found(words = "lease", searching = true)

    private fun found(
        words: String,
        files: List<FoundFile> = emptyList(),
        lately: List<FoundFile> = emptyList(),
        text: List<FoundText> = emptyList(),
        filesTotal: Int = files.size,
        linesTotal: Int = 0,
        searching: Boolean = false,
        problem: FilesProblem? = null,
    ) = FilesFound(
        words = words, files = files, filesTotal = filesTotal.toUInt(), filesMore = false, lately = lately, text = text,
        linesTotal = linesTotal.toUInt(), linesMore = false, searching = searching, problem = problem,
    )

    private fun file(place: String, name: String, lit: String = "", changed: LinesChanged? = null) = FoundFile(
        path = listOf(REPOSITORY, place, name).filter { it.isNotEmpty() }.joinToString("/"),
        folder = false,
        name = runs(name, lit),
        place = if (place.isEmpty()) emptyList() else runs(place, ""),
        changed = changed,
    )

    private fun text(place: String, name: String, more: Int, lines: List<Pair<Int, String>>) = FoundText(
        path = "$REPOSITORY/$place/$name",
        name = name,
        place = place,
        lines = lines.map { (line, text) -> FoundTextLine(line = line.toUInt(), runs = runs(text.trimStart(), "lease")) },
        more = more.toUInt(),
    )

    /** [text] with each [lit] in it lit, whatever its case. */
    private fun runs(text: String, lit: String): List<FoundRun> {
        if (lit.isEmpty()) return listOf(FoundRun(text, lit = false))
        return buildList {
            var from = 0
            while (from < text.length) {
                val at = text.indexOf(lit, from, ignoreCase = true)
                if (at < 0) break
                if (at > from) add(FoundRun(text.substring(from, at), lit = false))
                add(FoundRun(text.substring(at, at + lit.length), lit = true))
                from = at + lit.length
            }
            if (from < text.length) add(FoundRun(text.substring(from), lit = false))
        }
    }

    // --- Where a new agent starts ------------------------------------------------

    private val amux = choice("$HOME/src/amux", "~/src/amux", mark = repository("amuxhq/amux", mark = "ax", tint = 0, colour = 0x3B7DDDu))
    private val dotfiles = choice("$HOME/src/dotfiles", "~/src/dotfiles", mark = repository("ada/dotfiles", mark = "ds", tint = 3, colour = 0xB0593Cu))
    private val site = choice("$HOME/src/site", "~/src/site", mark = repository("ada/site", mark = "se", tint = 5, colour = 0x2F8F6Bu))
    private val notes = choice("$HOME/notes", "~/notes")

    private fun repository(remote: String, mark: String, tint: Int, colour: UInt) =
        Repository(key = remote, name = remote.substringAfterLast('/'), mark = mark, tint = tint.toUByte(), colour = colour)

    val used = choices(folders = listOf(amux, dotfiles), recent = listOf(site, notes))

    /** One folder in from home: repositories to take or look in, and folders to look in. */
    val walked = choices(
        inside = FileCrumb("src", "$HOME/src"),
        above = "~",
        folders = listOf(
            amux, dotfiles,
            choice("$HOME/src/experiments-from-the-summer-that-never-got-a-repository", "", takes = false),
            choice("$HOME/src/scratch", "", takes = false),
            site,
        ),
        take = choice("$HOME/src", "~/src"),
    )

    val typed = choices(
        words = "~/src/s",
        inside = FileCrumb("src", "$HOME/src"),
        folders = listOf(choice("$HOME/src/scratch", "~/src/scratch", takes = false), site),
    )
    val missing = choices(words = "~/scr/amux", missing = "~/scr")
    val noMatches = choices(words = "zebra")

    fun refused(problem: FilesProblem) = choices(problem = problem)

    private fun choices(
        words: String = "",
        inside: FileCrumb? = null,
        above: String? = null,
        folders: List<FolderChoice> = emptyList(),
        recent: List<FolderChoice> = emptyList(),
        take: FolderChoice? = null,
        missing: String? = null,
        problem: FilesProblem? = null,
    ) = FolderChoices(
        words = words, inside = inside, above = above, folders = folders, recent = recent,
        take = take, missing = missing, problem = problem, loading = false,
    )

    private fun choice(path: String, shown: String, takes: Boolean = true, mark: Repository? = null) = FolderChoice(
        path = path,
        shown = shown,
        name = listOf(FoundRun(path.substringAfterLast('/'), lit = false)),
        takes = takes,
        inRepository = mark != null,
        mark = mark,
    )
}
