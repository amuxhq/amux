package sh.amux.words

import sh.amux.appcore.FilesProblem

/** What the app says around a device's files. */
object FilesWords {
    const val FILES: String = "Files"
    const val IN_FILES: String = "In files"
    const val CHANGED: String = "Changed by this agent"
    const val LATELY: String = "Opened lately"
    const val NOTHING: String = "Nothing matches."
    const val ADD_TO_MESSAGE: String = "Add to Message"
    const val COPY: String = "Copy"
    const val REFRESH: String = "Refresh"
    const val BROWSE: String = "Browse Files"
    const val NEW_AGENT_HERE: String = "New Agent Here"
    const val SHOW_IN_REVIEW: String = "Show in Review"
    const val HOME: String = "Home"
    const val EMPTY: String = "Empty"
    const val CUT: String = "There is more here than is listed."
    const val TRY_AGAIN: String = "Try Again"
    const val FIND: String = "Find"
    const val FIND_IN_FILE: String = "Find in this file"
    const val NEXT_MATCH: String = "Next Match"
    const val PREVIOUS_MATCH: String = "Previous Match"

    /** "3 of 12": the match shown, of all the file holds. */
    fun match(at: Int, of: Int): String = "$at of $of"

    /**
     * The search field over a folder: names and text are found in all of a
     * repository, and elsewhere the rows listed are narrowed.
     */
    fun search(repository: Boolean): String = if (repository) "Search files and text" else "Filter this folder"

    /** "Browse build-box": into a device's folders from its home. */
    fun browse(device: String): String = "Browse $device"

    /** "Use “scratch”": takes a folder for a new agent. */
    fun use(folder: String): String = "Use “$folder”"

    /** A folder's name on its page: "~" is said as it is meant. */
    fun folder(name: String): String = if (name == "~") HOME else name

    /** "Line 48", "Lines 48–52". */
    fun lines(picked: IntRange): String = ChatWords.reviewLines(picked.first, picked.last)

    /** "62", or "60+" where only so many are counted. */
    fun count(total: Int, more: Boolean): String = if (more) "$total+" else total.toString()

    /** Under the lines of a file shown so far: "5 more lines". */
    fun moreFound(count: Int): String = if (count == 1) "1 more line" else "$count more lines"

    /** Why what was asked for can't be shown, said where it would have been. [device] is the one it is on. */
    fun problem(problem: FilesProblem, device: String, folder: Boolean): String = when (problem) {
        FilesProblem.Offline -> "$device is offline."
        FilesProblem.Gone -> if (folder) "This folder is gone." else "This file is gone."
        FilesProblem.NotAllowed -> "amux can’t read this ${if (folder) "folder" else "file"} on $device."
        FilesProblem.Ask -> "Allow amux on $device"
        FilesProblem.NotAFile -> "This is not a file."
        FilesProblem.NotAFolder -> "This is not a folder."
        is FilesProblem.Failed -> problem.reason
    }

    /** More about a problem, when there is something to do about it. */
    fun problemDetail(problem: FilesProblem): String? =
        if (problem == FilesProblem.Ask) "macOS is asking on that Mac’s own screen." else null

    /** The path typed for a new agent's folder leads nowhere. */
    fun noFolder(device: String, path: String): String = "$device has no folder called $path."

    const val NO_FOLDER_MATCHES: String = "No folder you’ve used matches. Type its path, or browse."
}
