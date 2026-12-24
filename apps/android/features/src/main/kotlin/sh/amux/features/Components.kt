package sh.amux.features

import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.layout.onSizeChanged
import sh.amux.design.AmuxIcon
import sh.amux.design.Icon
import androidx.compose.material3.ModalBottomSheetProperties

import androidx.compose.material3.SheetValue

import androidx.compose.material3.LocalTextStyle
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.rememberModalBottomSheetState
import sh.amux.design.IconSize
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import sh.amux.design.AmuxTheme
import sh.amux.design.Motion
import sh.amux.design.Space
import sh.amux.design.thumbTarget
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import sh.amux.design.Backdrop
import sh.amux.design.ProvideAmuxBackdrop
import sh.amux.design.ThumbTarget
import sh.amux.design.backdrop
import sh.amux.design.edgeTarget

/**
 * The single chromatic attention dot spent strictly on "needs you".
 */
@Composable
fun AmuxAttentionDot(
    modifier: Modifier = Modifier,
    size: Dp = 8.dp,
) {
    val accent = AmuxTheme.colors.accent
    Canvas(modifier = modifier.size(size)) {
        drawCircle(color = accent)
    }
}

/** Whose account is in front, on a 32 dp disc in a 48 dp touch area: nobody's without [initials]. */
@Composable
internal fun AmuxAccountAvatar(initials: String?, signedIn: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = AmuxTheme.colors
    val description = stringResource(R.string.accounts_switch_label)
    // The disc is the screen's account control, so it takes the interactive
    // tint when signed in.
    val (fill, edge) = when {
        initials == null -> colors.raised to AmuxTheme.metrics.hairline
        signedIn -> colors.accentFill to 0.dp
        else -> colors.sunken to AmuxTheme.metrics.hairline
    }
    Box(
        modifier = modifier
            .thumbTarget()
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier.size(32.dp).clip(CircleShape).background(fill).border(edge, colors.hairline, CircleShape),
            contentAlignment = Alignment.Center,
        ) {
            // The disc keeps its size, so its letters do too.
            if (initials != null) CappedFontScale {
                Text(
                    text = initials,
                    style = AmuxTheme.typography.badge,
                    color = if (signedIn) colors.onAccent else colors.inkMuted,
                    maxLines = 1,
                )
            } else {
                Icon(
                    icon = AmuxIcon.User,
                    contentDescription = null,
                    tint = colors.inkMuted,
                    modifier = Modifier.size(IconSize.Control),
                )
            }
        }
    }
}

/** Two letters for an account, from its name or its address. */
internal fun initials(account: String): String {
    val words = account.trim().substringBefore('@').split(Regex("[\\s._-]+")).filter { it.isNotEmpty() }
    return when (words.size) {
        0 -> "?"
        1 -> words[0].take(2).uppercase()
        else -> "${words[0].first()}${words[1].first()}".uppercase()
    }
}

enum class ActionButtonKind {
    Primary,
    Destructive,
    Outline,
    Quiet,

    /** An interactive tint for the one way in, such as Sign In. */
    Accent,
}

/**
 * Consistent amux button preserving the colour rule: primary actions use
 * neutral ink (never flooding the attention accent), destructive uses removed.
 *
 * Drawn 44 dp tall, as iOS draws its buttons; Material's own minimum
 * interactive size gives each one its 48 dp touch area without drawing it.
 */
@Composable
fun AmuxActionButton(
    label: String,
    kind: ActionButtonKind = ActionButtonKind.Primary,
    fillWidth: Boolean = false,
    enabled: Boolean = true,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val colors = AmuxTheme.colors
    val shape = RoundedCornerShape(AmuxTheme.metrics.controlRadius)
    val baseModifier = modifier
        .let { if (fillWidth) it.fillMaxWidth() else it }
        .heightIn(min = ButtonHeight)
    val padding = PaddingValues(horizontal = Space.l, vertical = Space.s)

    when (kind) {
        ActionButtonKind.Primary -> {
            Button(
                onClick = onClick,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.ink,
                    contentColor = colors.ground,
                    disabledContainerColor = colors.sunken,
                    disabledContentColor = colors.inkFaint,
                ),
                contentPadding = padding,
                modifier = baseModifier,
            ) {
                Text(
                    text = label,
                    style = AmuxTheme.typography.bodyEmphasis,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        ActionButtonKind.Destructive -> {
            Button(
                onClick = onClick,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.removed,
                    contentColor = colors.onRemoved,
                    disabledContainerColor = colors.sunken,
                    disabledContentColor = colors.inkFaint,
                ),
                contentPadding = padding,
                modifier = baseModifier,
            ) {
                Text(
                    text = label,
                    style = AmuxTheme.typography.bodyEmphasis,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        ActionButtonKind.Accent -> {
            Button(
                onClick = onClick,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.accentFill,
                    contentColor = colors.onAccent,
                    disabledContainerColor = colors.sunken,
                    disabledContentColor = colors.inkFaint,
                ),
                contentPadding = padding,
                modifier = baseModifier,
            ) {
                Text(
                    text = label,
                    style = AmuxTheme.typography.bodyEmphasis,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        ActionButtonKind.Quiet -> {
            Button(
                onClick = onClick,
                enabled = enabled,
                shape = shape,
                colors = ButtonDefaults.buttonColors(
                    containerColor = colors.sunken,
                    contentColor = colors.ink,
                    disabledContainerColor = colors.sunken,
                    disabledContentColor = colors.inkFaint,
                ),
                contentPadding = padding,
                modifier = baseModifier,
            ) {
                Text(
                    text = label,
                    style = AmuxTheme.typography.bodyEmphasis,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        ActionButtonKind.Outline -> {
            OutlinedButton(
                onClick = onClick,
                enabled = enabled,
                shape = shape,
                border = BorderStroke(AmuxTheme.metrics.hairline, colors.hairline),
                colors = ButtonDefaults.outlinedButtonColors(
                    contentColor = colors.ink,
                    disabledContentColor = colors.inkFaint,
                ),
                contentPadding = padding,
                modifier = baseModifier,
            ) {
                Text(
                    text = label,
                    style = AmuxTheme.typography.bodyEmphasis,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** iOS's button height; a larger font grows the button past it. */
private val ButtonHeight = 44.dp

/**
 * The one bottom sheet setup every sheet in the app goes through: expanded at
 * once, on the raised surface so it reads apart from the page behind it in
 * dark mode, with cards inside it on sunken.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AmuxSheet(
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    contentWindowInsets: @Composable () -> WindowInsets = { BottomSheetDefaults.windowInsets },
    // False for a sheet that asks a question only its buttons answer: a
    // swipe, a tap outside or Back would otherwise answer it by accident.
    dismissible: Boolean = true,
    ground: Color = AmuxTheme.colors.raised,
    // False sends it down, and then says that it is gone.
    open: Boolean = true,
    onGone: () -> Unit = {},
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = AmuxTheme.colors
    val mayGo by rememberUpdatedState(dismissible)
    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { mayGo || it != SheetValue.Hidden },
    )
    // Material opens a sheet to the height it had when it started, so one that
    // grew on the way up would end with its foot below the screen. It is also
    // left wherever it had got to by a height that changes twice in a row, as
    // under a rising keyboard, and by one wanted again on its way down.
    var height by remember { mutableIntStateOf(0) }
    LaunchedEffect(open, height) {
        if (!open) {
            sheetState.hide()
            onGone()
        } else if (height > 0) {
            sheetState.expand()
        }
    }
    ModalBottomSheet(
        // Material still reports Back as a dismissal when the sheet refuses
        // to hide, so an undismissible sheet ignores it here as well.
        onDismissRequest = { if (dismissible) onDismissRequest() },
        sheetState = sheetState,
        properties = ModalBottomSheetProperties(
            shouldDismissOnBackPress = dismissible,
            shouldDismissOnClickOutside = dismissible,
        ),
        modifier = modifier,
        containerColor = ground,
        contentColor = colors.ink,
        contentWindowInsets = contentWindowInsets,
        dragHandle = null,
    ) {
        ProvideAmuxBackdrop(Backdrop.Raised) {
            Column(Modifier.onSizeChanged { height = it.height }) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 12.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        modifier = Modifier
                            .size(width = 32.dp, height = 4.dp)
                            .clip(CircleShape)
                            .background(colors.inkFaint.copy(alpha = 0.4f)),
                    )
                }
                content()
            }
        }
    }
}

/**
 * What an action does, one line each: a check for what stays and a cross
 * for what goes, or an ellipsis while it is still being found out.
 */
@Composable
internal fun ConsequenceRow(
    kept: Boolean,
    text: String,
    modifier: Modifier = Modifier,
    pending: Boolean = false,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Icon(
            icon = when {
                pending -> AmuxIcon.Ellipsis
                kept -> AmuxIcon.Check
                else -> AmuxIcon.X
            },
            contentDescription = null,
            tint = if (kept || pending) colors.inkMuted else colors.removed,
            modifier = Modifier
                .padding(top = 2.dp)
                .size(IconSize.Inline),
        )
        Text(
            text = text,
            style = AmuxTheme.typography.detail,
            color = if (kept || pending) colors.inkMuted else colors.ink,
            modifier = Modifier.weight(1f),
        )
    }
}

/**
 * Text field colours: filled with the surface the field sits on, so a field
 * in a card is the card's colour rather than a black hole in a grey card.
 */
@Composable
internal fun amuxTextFieldColors() = OutlinedTextFieldDefaults.colors(
    focusedBorderColor = AmuxTheme.colors.ink,
    unfocusedBorderColor = AmuxTheme.colors.hairline,
    errorBorderColor = AmuxTheme.colors.accent,
    focusedContainerColor = AmuxTheme.backdrop,
    unfocusedContainerColor = AmuxTheme.backdrop,
    disabledContainerColor = AmuxTheme.backdrop,
    errorContainerColor = AmuxTheme.backdrop,
    cursorColor = AmuxTheme.colors.accent,
)

// --- Bars, headers and trailing marks ---------------------------------------

/**
 * The one top bar every screen uses.
 *
 * A pushed screen gets iOS's inline title: one 17 sp semibold line with an
 * optional caption under it. A tab's root screen ([large]) gets the large
 * title instead. Either way the bar grows with its text rather than clipping
 * it, so a two-line title at the largest font scale still fits, and it has no
 * rule under it: once content has scrolled under it ([scrolled]) its fill
 * steps off the page, as Material's scrolled bar does.
 *
 * With [onNavigate], a back arrow (or [navigationIcon]) leads, and the title
 * starts where Material's bar puts it; without one, the title starts on the
 * screen margin. [below] draws under the title row on the same fill, for a
 * search field that belongs to the bar. [onTitle] is what a press on the title
 * does. [subtitleContent] stands in for
 * [subtitle] when the caption line carries coloured counts.
 */
@Composable
fun AmuxTopBar(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    subtitleColor: Color = AmuxTheme.colors.inkMuted,
    subtitleModifier: Modifier = Modifier,
    titleModifier: Modifier = Modifier,
    large: Boolean = false,
    scrolled: Boolean = false,
    onNavigate: (() -> Unit)? = null,
    navigationIcon: AmuxIcon = AmuxIcon.ArrowLeft,
    navigationLabel: String? = null,
    navigationModifier: Modifier = Modifier,
    onTitle: (() -> Unit)? = null,
    subtitleContent: (@Composable () -> Unit)? = null,
    below: (@Composable ColumnScope.() -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    val colors = AmuxTheme.colors
    val fill by animateColorAsState(
        targetValue = if (scrolled) colors.barScrolled else colors.ground,
        animationSpec = Motion.standardAnimationSpec(),
        label = "barFill",
    )
    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(fill)
            .windowInsetsPadding(TopAppBarDefaults.windowInsets),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = TopBarMinHeight)
                .padding(horizontal = BarEdgeInset),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (onNavigate != null) {
                IconButton(onClick = onNavigate, modifier = navigationModifier) {
                    Icon(
                        icon = navigationIcon,
                        contentDescription = navigationLabel ?: stringResource(R.string.action_back),
                        tint = colors.ink,
                    )
                }
            }
            Column(
                modifier = Modifier
                    .weight(1f)
                    .padding(
                        start = if (onNavigate != null) BarEdgeInset else Space.margin - BarEdgeInset,
                        end = BarEdgeInset,
                    )
                    .then(
                        when (onTitle) {
                            null -> Modifier
                            else -> Modifier.clip(RoundedCornerShape(Space.s)).clickable(role = Role.Button, onClick = onTitle)
                        },
                    )
                    .padding(vertical = Space.s),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = title,
                        style = if (large) AmuxTheme.typography.screenTitle else AmuxTheme.typography.identifier,
                        color = colors.ink,
                        maxLines = if (onTitle == null) 2 else 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = titleModifier.weight(1f, fill = false).semantics { heading() },
                    )
                    if (onTitle != null) {
                        Icon(
                            icon = AmuxIcon.ChevronRight,
                            contentDescription = null,
                            tint = colors.inkFaint,
                            modifier = Modifier.padding(start = 3.dp).size(13.dp),
                        )
                    }
                }
                if (subtitleContent != null) {
                    CompositionLocalProvider(LocalTextStyle provides AmuxTheme.typography.caption) {
                        subtitleContent()
                    }
                } else if (!subtitle.isNullOrEmpty()) {
                    Text(
                        text = subtitle,
                        style = AmuxTheme.typography.caption,
                        color = subtitleColor,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        modifier = subtitleModifier,
                    )
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, content = actions)
        }
        below?.invoke(this)
    }
}

/** Material's top bar height, kept as the bar's minimum. */
private val TopBarMinHeight = 64.dp

/** Material's inset between a bar's edge and its 48 dp icon buttons. */
private val BarEdgeInset = 4.dp

/**
 * The one header every sheet uses: the title on the content margin in the
 * pushed bar's inline style, an optional caption under it, and a close cross
 * whose glyph sits on the trailing content edge. Like the top bar it draws no
 * rule; it changes fill once the sheet's content has [scrolled] under it.
 */
@Composable
fun AmuxSheetHeader(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    titleModifier: Modifier = Modifier,
    scrolled: Boolean = false,
    onClose: (() -> Unit)? = null,
    closeLabel: String? = null,
    closeModifier: Modifier = Modifier,
    closeEnabled: Boolean = true,
    trailing: @Composable RowScope.() -> Unit = {},
) {
    val colors = AmuxTheme.colors
    val fill by animateColorAsState(
        targetValue = if (scrolled) colors.sunken else AmuxTheme.backdrop,
        animationSpec = Motion.standardAnimationSpec(),
        label = "sheetHeaderFill",
    )
    Row(
        modifier = modifier
            .fillMaxWidth()
            .background(fill)
            .heightIn(min = ThumbTarget.MinSize + Space.s)
            .padding(horizontal = Space.margin, vertical = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = title,
                style = AmuxTheme.typography.identifier,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = titleModifier.semantics { heading() },
            )
            if (!subtitle.isNullOrEmpty()) {
                Text(
                    text = subtitle,
                    style = AmuxTheme.typography.caption,
                    color = colors.inkMuted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        trailing()
        if (onClose != null) {
            AmuxEdgeIconButton(
                icon = AmuxIcon.X,
                contentDescription = closeLabel ?: stringResource(R.string.action_close),
                onClick = onClose,
                ink = GlyphInk.Close,
                tint = colors.ink,
                enabled = closeEnabled,
                modifier = closeModifier,
            )
        }
    }
}

/**
 * How much of a Material glyph's 24-unit box its ink fills across, so an
 * edge-aligned button can put the ink, not the box, on the content edge.
 */
object GlyphInk {
    const val Close = 14f / 24f
    const val Default = 20f / 24f
}

/**
 * The least room an edge button takes. A glyph narrower than this would spill
 * its 48 dp target past the screen margin and off the screen's edge; it sits
 * a hair inside the content edge instead.
 */
private val EdgeLeastFootprint = ThumbTarget.MinSize - Space.margin * 2

/**
 * An icon button whose glyph sits on the content edge it shares with the text
 * around it, while its touch area stays 48 dp and spills into the padding.
 * See [edgeTarget]. [ink] is the share of the icon box the glyph fills across
 * ([GlyphInk]); [modifier] lands on the 48 dp target, so test tags go there.
 */
@Composable
fun AmuxEdgeIconButton(
    icon: AmuxIcon,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    size: Dp = IconSize.Row,
    ink: Float = GlyphInk.Default,
    tint: Color = AmuxTheme.colors.inkMuted,
    enabled: Boolean = true,
) {
    AmuxEdgeTarget(
        footprint = maxOf(size * ink, EdgeLeastFootprint),
        footprintHeight = size,
        onClick = onClick,
        contentDescription = contentDescription,
        modifier = modifier,
        enabled = enabled,
    ) {
        Icon(
            icon = icon,
            contentDescription = null,
            tint = tint,
            modifier = Modifier.size(size),
        )
    }
}

/**
 * A control drawn [footprint] wide (a disc, a glyph) that takes only that
 * room in its row and centres a 48 dp touch target on it. See [edgeTarget].
 */
@Composable
fun AmuxEdgeTarget(
    footprint: Dp,
    onClick: () -> Unit,
    contentDescription: String,
    modifier: Modifier = Modifier,
    footprintHeight: Dp = footprint,
    enabled: Boolean = true,
    content: @Composable () -> Unit,
) {
    Box(
        modifier = Modifier
            .edgeTarget(footprint, footprintHeight)
            .then(modifier)
            .clip(CircleShape)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { this.contentDescription = contentDescription },
        contentAlignment = Alignment.Center,
    ) {
        content()
    }
}

/**
 * Holds [content]'s text at no more than [maxScale] of its size, for a bar
 * whose height cannot grow with the text (the chat's header capsules). iOS
 * caps the same header at its extra-large text size, about 1.15×.
 */
@Composable
fun CappedFontScale(maxScale: Float = 1.15f, content: @Composable () -> Unit) {
    val density = LocalDensity.current
    if (density.fontScale <= maxScale) {
        content()
    } else {
        CompositionLocalProvider(
            LocalDensity provides Density(density.density, maxScale),
            content = content,
        )
    }
}
