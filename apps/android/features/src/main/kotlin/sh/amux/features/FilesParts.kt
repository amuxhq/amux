package sh.amux.features

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import sh.amux.design.AmuxChrome
import sh.amux.design.AmuxColors
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxShapes
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.IconSize
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.appcore.FileCrumb
import sh.amux.appcore.FilesProblem
import sh.amux.uiformat.FoundRun
import sh.amux.appcore.RowState
import sh.amux.words.FilesWords

/** Test tags of the pages that show a device's files. */
object FilesTags {
    const val FOLDER: String = "files.folder"
    const val ROWS: String = "files.rows"
    const val BACK: String = "files.back"
    const val MORE: String = "files.more"
    const val REFRESH: String = "files.refresh"
    const val NEW_AGENT: String = "files.newAgent"
    const val FINDER: String = "files.finder"
    const val CRUMBS: String = "files.crumbs"
    const val LOADING: String = "files.loading"
    const val PROBLEM: String = "files.problem"
    const val TRY_AGAIN: String = "files.tryAgain"
    const val EMPTY: String = "files.empty"
    const val SEARCH: String = "files.search"
    const val FIELD: String = "files.search.field"
    const val CLOSE: String = "files.search.close"
    const val NOTHING: String = "files.search.nothing"

    fun row(name: String): String = "files.row.$name"
    fun crumb(name: String): String = "files.crumb.$name"
    fun found(path: String): String = "files.found.$path"
    fun foundLine(path: String, line: Int): String = "files.found.$path:$line"
    fun foundMore(path: String): String = "files.found.more.$path"
}

/**
 * The folders to what a page shows, each leading there. The path keeps to
 * one line and scrolls sideways, opening on its end, which is where the
 * page is.
 */
@Composable
internal fun FileCrumbs(crumbs: List<FileCrumb>, onOpen: (String) -> Unit, modifier: Modifier = Modifier) {
    if (crumbs.size < 2) return
    val colors = AmuxTheme.colors
    val scroll = rememberScrollState()
    LaunchedEffect(scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    Row(
        modifier = modifier
            .fillMaxWidth()
            .horizontalScroll(scroll)
            .padding(horizontal = Space.margin - Space.xs)
            .testTag(FilesTags.CRUMBS),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (crumb in crumbs) {
            val last = crumb === crumbs.last()
            // The mark after a name is part of what is pressed, so short names are wide enough to hit without gaps between them.
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier
                    .heightIn(min = ThumbTarget.MinSize)
                    .then(
                        if (last) {
                            Modifier
                        } else {
                            Modifier.widthIn(min = ThumbTarget.MinSize).clickable(role = Role.Button) { onOpen(crumb.path) }
                        },
                    )
                    .padding(start = Space.xs)
                    .testTag(FilesTags.crumb(crumb.name)),
            ) {
                Text(
                    text = FilesWords.folder(crumb.name),
                    style = AmuxTheme.typography.detail,
                    color = if (last) colors.ink else colors.inkMuted,
                    maxLines = 1,
                    softWrap = false,
                )
                if (!last) {
                    Icon(
                        icon = AmuxIcon.ChevronRight,
                        contentDescription = null,
                        tint = colors.inkFaint,
                        modifier = Modifier.padding(start = Space.xs).size(IconSize.Small),
                    )
                }
            }
        }
    }
}

/** The way into a search, at the foot of a page where a thumb reaches it. */
@Composable
internal fun FinderPill(words: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    AmuxChrome(shape = AmuxShapes.Pill, modifier = modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .clickable(role = Role.Button, onClick = onClick)
                .heightIn(min = ThumbTarget.MinSize)
                .padding(horizontal = Space.l, vertical = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
        ) {
            Icon(
                icon = AmuxIcon.Search,
                contentDescription = null,
                tint = colors.inkMuted,
                modifier = Modifier.size(IconSize.Control),
            )
            Text(
                text = words,
                style = AmuxTheme.typography.body,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Something on its way, said where it will be. */
@Composable
internal fun FilesWaiting(words: String, modifier: Modifier = Modifier) {
    Row(
        modifier = modifier
            .padding(horizontal = Space.margin, vertical = Space.l)
            .semantics(mergeDescendants = true) {}
            .testTag(FilesTags.LOADING),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s + Space.xxs),
    ) {
        AmuxStateMark(state = RowState.Working)
        Text(text = words, style = AmuxTheme.typography.body, color = AmuxTheme.colors.inkMuted)
    }
}

/** Why there is nothing to show, where it would have been. */
@Composable
internal fun FilesProblemNote(
    problem: FilesProblem,
    device: String,
    folder: Boolean,
    modifier: Modifier = Modifier,
    onTryAgain: (() -> Unit)? = null,
) {
    val colors = AmuxTheme.colors
    Column(
        modifier = modifier
            .fillMaxWidth()
            .padding(horizontal = Space.margin, vertical = Space.l),
        verticalArrangement = Arrangement.spacedBy(Space.l),
    ) {
        Column(
            verticalArrangement = Arrangement.spacedBy(Space.xs),
            modifier = Modifier
                .semantics(mergeDescendants = true) {}
                .testTag(FilesTags.PROBLEM),
        ) {
            Text(
                text = FilesWords.problem(problem, device = device, folder = folder),
                style = AmuxTheme.typography.bodyEmphasis,
                color = colors.ink,
            )
            FilesWords.problemDetail(problem)?.let {
                Text(text = it, style = AmuxTheme.typography.detail, color = colors.inkMuted)
            }
        }
        if (onTryAgain != null) {
            AmuxActionButton(
                label = FilesWords.TRY_AGAIN,
                kind = ActionButtonKind.Outline,
                onClick = onTryAgain,
                modifier = Modifier.testTag(FilesTags.TRY_AGAIN),
            )
        }
    }
}

@Composable
internal fun FilesMenuItem(label: String, icon: AmuxIcon, tag: String, onClick: () -> Unit) {
    val colors = AmuxTheme.colors
    DropdownMenuItem(
        text = { Text(text = label, color = colors.ink) },
        leadingIcon = { Icon(icon = icon, contentDescription = null, tint = colors.inkMuted) },
        onClick = onClick,
        modifier = Modifier.testTag(tag),
    )
}

/** The mark of a file or folder in a list. */
internal fun fileIcon(name: String, folder: Boolean): AmuxIcon = when {
    folder -> AmuxIcon.Folder
    name.substringAfterLast('.', "").lowercase() in PROSE -> AmuxIcon.FileText
    else -> AmuxIcon.File
}

private val PROSE = setOf("md", "markdown", "mdx", "txt")

/** Words found by a search, with what was typed lit. */
internal fun AmuxColors.foundText(runs: List<FoundRun>): AnnotatedString = buildAnnotatedString {
    for (run in runs) {
        if (run.lit) withStyle(SpanStyle(color = accent, fontWeight = FontWeight.SemiBold)) { append(run.text) } else append(run.text)
    }
}
