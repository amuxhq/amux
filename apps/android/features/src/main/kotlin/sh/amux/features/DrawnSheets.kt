package sh.amux.features

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import sh.amux.appcore.ReportView
import sh.amux.appphone.PhonePlace
import sh.amux.bridge.DrawnBar
import sh.amux.bridge.DrawnSheet
import sh.amux.design.AmuxGround
import sh.amux.design.AmuxTheme

/**
 * What the core has over everything, on a sheet as tall as what is in it or
 * on the whole screen. One whose answer was given, or that gave way to
 * another, goes down as it last was. [picture] is one the platform holds, by
 * the source the core knows it as.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DrawnSheets(pages: DrawnPages, sheet: DrawnSheet?, with: DrawnWith, picture: (ULong) -> ByteArray?) {
    val up = remember(pages) { mutableStateListOf<DrawnSheet>() }
    LaunchedEffect(sheet) {
        val at = up.indexOfFirst { it.id == sheet?.id }
        if (sheet != null) if (at < 0) up += sheet else up[at] = sheet
    }
    for (one in up) {
        key(one.id) {
            val name = "sheet ${one.id}"
            val drawn = pages.of(name, PhonePlace.Sheet(one.id))
            val gone = {
                up -= one
                pages.forget(name)
            }
            val there = one.id == sheet?.id
            val away = { one.shuts?.let(with.send) ?: Unit }
            if (drawn == null) {
                LaunchedEffect(Unit) { gone() }
            } else if (one.whole || one.tall) {
                if (!there) LaunchedEffect(Unit) { gone() }
                BackHandler(onBack = away)
                Froze(drawn, with, picture)
                AmuxGround(Modifier.fillMaxSize().testTag(TestTags.DRAWN_SHEET)) {
                    Column(Modifier.fillMaxSize()) {
                        drawn.bar?.let { PlaceBar(it, drawn.scrolled, back = null) }
                        DrawnPlace(drawn, with, Modifier.weight(1f))
                    }
                }
            } else {
                AmuxSheet(
                    onDismissRequest = away,
                    dismissible = one.shuts != null || !there,
                    contentWindowInsets = { WindowInsets(0, 0, 0, 0) },
                    ground = AmuxTheme.colors.ground,
                    open = there,
                    onGone = gone,
                    modifier = Modifier.testTag(TestTags.DRAWN_SHEET),
                ) {
                    drawn.bar?.takeIf { it.title.isNotEmpty() }?.let { Head(it, drawn.scrolled) }
                    DrawnPlace(drawn, with, inSheet = true)
                }
            }
        }
    }
}

/** The title of a sheet that was only opened, and its way out. */
@Composable
private fun Head(bar: DrawnBar, scrolled: Boolean) {
    val shut = (bar.start + bar.end).firstOrNull()
    AmuxSheetHeader(
        title = bar.title,
        scrolled = scrolled,
        onClose = shut?.act?.let { { it.act() } },
        closeLabel = shut?.name,
    )
}

/** Gives a report's page the screen it is of. */
@Composable
private fun Froze(drawn: Drawn, with: DrawnWith, picture: (ULong) -> ByteArray?) {
    val open = (with.mirror.shared.pages.report.value as? ReportView.Open)?.v1
    val source = open?.pictures?.firstOrNull()?.source ?: return
    LaunchedEffect(drawn, source) {
        withContext(Dispatchers.IO) { picture(source) }?.let(drawn.page::froze)
    }
}
