package sh.amux.features

import android.webkit.MimeTypeMap
import android.widget.VideoView
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import sh.amux.design.AmuxIcon
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import kotlin.math.max
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import sh.amux.design.Icon
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import java.io.File
import sh.amux.design.AmuxHairline
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.appcore.Row

/** Attachment preview currently opened in a full-screen dialog. */
@Immutable
data class ChatOpenedAttachmentUi(
    val name: String,
    val bytes: ByteArray? = null,
    val isImage: Boolean = true,
    val file: File? = null,
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is ChatOpenedAttachmentUi) return false
        return name == other.name &&
            bytes.contentEquals(other.bytes) &&
            isImage == other.isImage &&
            file == other.file
    }

    override fun hashCode(): Int {
        var result = name.hashCode()
        result = 31 * result + (bytes?.contentHashCode() ?: 0)
        result = 31 * result + isImage.hashCode()
        result = 31 * result + (file?.hashCode() ?: 0)
        return result
    }
}

/** A picture of a chat's over the app, with the ways to open it in another app or share it. */
@Composable
fun ShownPictureDialog(
    name: String,
    bytes: ByteArray,
    file: File,
    onOpenExternally: (File) -> Unit,
    onShare: (File) -> Unit,
    onDismiss: () -> Unit,
) = AttachmentPreviewDialog(ChatOpenedAttachmentUi(name = name, bytes = bytes, file = file), onOpenExternally, onShare, onDismiss)

@Composable
internal fun AttachmentPreviewDialog(
    attachment: ChatOpenedAttachmentUi,
    onOpenExternally: (File) -> Unit,
    onShare: (File) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val closeLabel = stringResource(R.string.action_close)
    val bitmap = rememberDecodedImage(bytes = attachment.bytes, maxPx = rememberScreenMaxPx()).bitmapOrNull
    val localFile = attachment.file
    // A swipe down puts the preview away, as a photo viewer's does: the page
    // follows the finger, and goes once it has travelled far enough or was
    // flung; otherwise it springs back.
    val scope = rememberCoroutineScope()
    val pulled = remember { Animatable(0f) }
    val farEnough = with(LocalDensity.current) { DISMISS_DISTANCE.toPx() }
    val drag = rememberDraggableState { delta ->
        scope.launch { pulled.snapTo(max(0f, pulled.value + delta)) }
    }

    Dialog(
        onDismissRequest = onDismiss,
        // Over all of the screen: the system would else keep its window from
        // under the bars, and dim what shows there.
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val view = LocalView.current
        SideEffect {
            val window = (view.parent as? DialogWindowProvider)?.window ?: return@SideEffect
            with(WindowCompat.getInsetsController(window, view)) {
                isAppearanceLightStatusBars = !colors.dark
                isAppearanceLightNavigationBars = !colors.dark
            }
        }
        Column(
            modifier = Modifier
                .fillMaxSize()
                .graphicsLayer {
                    translationY = pulled.value
                    alpha = 1f - (pulled.value / (farEnough * 4)).coerceAtMost(0.5f)
                }
                .draggable(
                    state = drag,
                    orientation = Orientation.Vertical,
                    onDragStopped = { velocity ->
                        if (pulled.value > farEnough || velocity > DISMISS_VELOCITY) {
                            onDismiss()
                        } else {
                            pulled.animateTo(0f)
                        }
                    },
                )
                .background(colors.ground)
                .safeDrawingPadding()
                .testTag(ChatScreenTags.PREVIEW_DIALOG),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = Space.m, vertical = Space.s),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.s),
            ) {
                Text(
                    text = attachment.name,
                    style = AmuxTheme.typography.bodyEmphasis,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                IconButton(
                    onClick = onDismiss,
                    modifier = Modifier.testTag(ChatScreenTags.PREVIEW_CLOSE),
                ) {
                    Icon(
                        icon = AmuxIcon.X,
                        contentDescription = closeLabel,
                        tint = colors.ink,
                    )
                }
            }
            AmuxHairline()
            Box(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .padding(Space.l),
                contentAlignment = Alignment.Center,
            ) {
                if (localFile != null && localFile.isVideo) {
                    VideoPlayer(file = localFile, name = attachment.name)
                } else if (bitmap != null) {
                    Image(
                        bitmap = bitmap,
                        contentDescription = attachment.name,
                        contentScale = ContentScale.Fit,
                        modifier = Modifier.fillMaxSize(),
                    )
                } else {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.m),
                    ) {
                        Icon(
                            icon = AmuxIcon.FileText,
                            contentDescription = null,
                            tint = colors.inkMuted,
                            modifier = Modifier.size(40.dp),
                        )
                        Text(
                            text = attachment.name,
                            style = AmuxTheme.typography.mono,
                            color = colors.ink,
                        )
                        Text(
                            text = stringResource(R.string.chat_preview_unavailable),
                            style = AmuxTheme.typography.detail,
                            color = colors.inkMuted,
                            textAlign = TextAlign.Center,
                        )
                        if (localFile != null) {
                            Row(
                                horizontalArrangement = Arrangement.spacedBy(Space.s),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                AmuxActionButton(
                                    label = stringResource(R.string.chat_preview_open),
                                    kind = ActionButtonKind.Primary,
                                    onClick = { onOpenExternally(localFile) },
                                    modifier = Modifier.testTag(ChatScreenTags.PREVIEW_OPEN),
                                )
                                AmuxActionButton(
                                    label = stringResource(R.string.chat_preview_share),
                                    kind = ActionButtonKind.Outline,
                                    onClick = { onShare(localFile) },
                                    modifier = Modifier.testTag(ChatScreenTags.PREVIEW_SHARE),
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

/** Whether its name says the phone's player should have it. */
private val File.isVideo: Boolean
    get() = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension.lowercase())?.startsWith("video/") == true

/**
 * The video playing, with a bar under it to pause it and move about in it.
 * It starts by itself: the play button on its picture was the ask to play it.
 */
@Composable
private fun VideoPlayer(file: File, name: String) {
    val colors = AmuxTheme.colors
    val context = LocalContext.current
    val video = remember(file) {
        VideoView(context).apply {
            contentDescription = name
            setVideoPath(file.path)
            start()
        }
    }
    var playing by remember(video) { mutableStateOf(true) }
    var length by remember(video) { mutableIntStateOf(0) }
    var position by remember(video) { mutableIntStateOf(0) }
    LaunchedEffect(video) {
        while (true) {
            playing = video.isPlaying
            length = video.duration.coerceAtLeast(0)
            position = video.currentPosition
            delay(PLAYER_TICK)
        }
    }
    val toggle = {
        if (video.isPlaying) video.pause() else video.start()
        playing = video.isPlaying
    }
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .clickable(interactionSource = null, indication = null, onClick = toggle),
            contentAlignment = Alignment.Center,
        ) {
            AndroidView(
                factory = { video },
                onRelease = { it.stopPlayback() },
                modifier = Modifier.testTag(ChatScreenTags.PREVIEW_VIDEO),
            )
        }
        Row(
            modifier = Modifier.fillMaxWidth().padding(top = Space.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            IconButton(onClick = toggle) {
                Icon(
                    icon = if (playing) AmuxIcon.Pause else AmuxIcon.Play,
                    contentDescription = stringResource(if (playing) R.string.chat_preview_pause else R.string.chat_preview_play),
                    tint = colors.ink,
                )
            }
            val positionLabel = stringResource(R.string.chat_preview_position)
            PlayerBar(
                at = if (length == 0) 0f else position.toFloat() / length,
                onMove = { to ->
                    position = (to * length).toInt()
                    video.seekTo(position)
                },
                modifier = Modifier.weight(1f).semantics { contentDescription = positionLabel },
            )
            Text(
                text = stringResource(
                    R.string.chat_preview_played,
                    DecodedImages.clock(position.toLong()),
                    DecodedImages.clock(length.toLong()),
                ),
                style = AmuxTheme.typography.caption.copy(fontFeatureSettings = "tnum"),
                color = colors.inkMuted,
            )
        }
    }
}

/** How far the video has played, as a thin line with a knob to drag. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PlayerBar(at: Float, onMove: (Float) -> Unit, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    Slider(
        value = at.coerceIn(0f, 1f),
        onValueChange = onMove,
        modifier = modifier,
        thumb = { Box(Modifier.size(14.dp).background(colors.ink, CircleShape)) },
        track = { slider ->
            Box(Modifier.fillMaxWidth().height(3.dp).background(colors.hairline, CircleShape)) {
                Box(Modifier.fillMaxWidth(slider.value).height(3.dp).background(colors.ink, CircleShape))
            }
        },
    )
}

/** How often the bar under a playing video catches up with it. */
private const val PLAYER_TICK: Long = 100

/** How far a swipe down carries the preview before letting go puts it away. */
private val DISMISS_DISTANCE = 120.dp

/** How fast, in pixels a second, a downward fling puts the preview away. */
private const val DISMISS_VELOCITY = 1_500f
