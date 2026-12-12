package sh.amux.words

import sh.amux.appvalues.Directory

/**
 * Where an agent is most likely wanted, for the folder to start on and the
 * chips under it: where agents were started lately, a repository or not,
 * then the repositories none was.
 */
fun likelyFolders(recent: List<Directory>, repositories: List<Directory>): List<Directory> {
    val (used, unused) = (recent + repositories).partition { it.lastUsedMs != null }
    return used.sortedByDescending { it.lastUsedMs } + unused
}
