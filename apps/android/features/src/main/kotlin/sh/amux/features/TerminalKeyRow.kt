package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import sh.amux.appvalues.TerminalControlKey
import sh.amux.appvalues.TerminalRowKey
import sh.amux.design.AmuxIcon
import sh.amux.design.AmuxTheme
import sh.amux.design.Icon
import sh.amux.design.Space
import sh.amux.design.ThumbTarget

/**
 * The keys a phone's keyboard has not, over it: the shell's, or a full-screen
 * program's while one has the screen, as the runtime lists them.
 *
 * ⌃ is armed for one key by a tap and locked by two, and says which: filled
 * while it applies, with a bar under it while it stays.
 */
@Composable
internal fun TerminalKeyRow(
    keys: List<TerminalRowKey>,
    control: TerminalControlKey,
    keyboardShown: Boolean,
    onKey: (TerminalRowKey) -> Unit,
    onControl: (twice: Boolean) -> Unit,
    onKeyboard: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = AmuxTheme.colors
    val twice = LocalViewConfiguration.current.doubleTapTimeoutMillis
    // When ⌃ was last tapped; a tap arms it at once, and the second of two
    // locks it, so one tap never waits to see whether another follows.
    val lastControl = remember { longArrayOf(Long.MIN_VALUE) }
    // Every key has the width its label needs and shares what is left.
    CappedFontScale(maxScale = 1.3f) {
        Row(
            modifier = modifier
                .fillMaxWidth()
                .background(colors.ground)
                .padding(horizontal = Space.xs),
            horizontalArrangement = Arrangement.SpaceEvenly,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            for (key in keys) {
                val armed = key == TerminalRowKey.CONTROL && control != TerminalControlKey.OFF
                val spoken = key.spoken(keyboardShown)
                val state = when {
                    key != TerminalRowKey.CONTROL || control == TerminalControlKey.OFF -> null
                    control == TerminalControlKey.ARMED -> stringResource(R.string.terminal_key_control_armed)
                    else -> stringResource(R.string.terminal_key_control_locked)
                }
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .height(ThumbTarget.MinSize)
                        .clickable(role = Role.Button) {
                            when (key) {
                                TerminalRowKey.CONTROL -> {
                                    val now = System.nanoTime() / 1_000_000
                                    val double = lastControl[0] != Long.MIN_VALUE && now - lastControl[0] <= twice
                                    lastControl[0] = if (double) Long.MIN_VALUE else now
                                    onControl(double)
                                }
                                TerminalRowKey.KEYBOARD -> onKeyboard()
                                else -> onKey(key)
                            }
                        }
                        .semantics {
                            contentDescription = spoken
                            state?.let { stateDescription = it }
                        }
                        .testTag(TerminalTags.key(key)),
                    contentAlignment = Alignment.Center,
                ) {
                    Box(
                        modifier = Modifier
                            .padding(horizontal = Space.xxs)
                            .fillMaxWidth()
                            .height(KeyHeight)
                            .clip(RoundedCornerShape(Space.s))
                            .background(if (armed) colors.ink else colors.sunken),
                        contentAlignment = Alignment.Center,
                    ) {
                        val ink = if (armed) colors.ground else colors.ink
                        if (key == TerminalRowKey.KEYBOARD) {
                            Icon(
                                icon = if (keyboardShown) AmuxIcon.KeyboardOff else AmuxIcon.Keyboard,
                                contentDescription = null,
                                modifier = Modifier.size(20.dp),
                                tint = ink,
                            )
                        } else {
                            Text(
                                text = key.label(),
                                style = AmuxTheme.typography.detail,
                                color = ink,
                                maxLines = 1,
                                softWrap = false,
                                overflow = TextOverflow.Visible,
                            )
                        }
                        if (key == TerminalRowKey.CONTROL && control == TerminalControlKey.LOCKED) {
                            Box(
                                modifier = Modifier
                                    .align(Alignment.BottomCenter)
                                    .padding(bottom = Space.xs)
                                    .width(14.dp)
                                    .height(2.dp)
                                    .background(ink, RoundedCornerShape(1.dp)),
                            )
                        }
                    }
                }
            }
        }
    }
}

private val KeyHeight = 38.dp

@Composable
private fun TerminalRowKey.label(): String = stringResource(
    when (this) {
        TerminalRowKey.TAB -> R.string.terminal_key_tab
        TerminalRowKey.RIGHT -> R.string.terminal_key_right
        TerminalRowKey.UP -> R.string.terminal_key_up
        TerminalRowKey.DOWN -> R.string.terminal_key_down
        TerminalRowKey.LEFT -> R.string.terminal_key_left
        TerminalRowKey.CONTROL_C -> R.string.terminal_key_control_c
        TerminalRowKey.ESCAPE -> R.string.terminal_key_escape
        TerminalRowKey.CONTROL -> R.string.terminal_key_control
        TerminalRowKey.QUIT -> R.string.terminal_key_quit
        TerminalRowKey.SPACE -> R.string.terminal_key_space
        TerminalRowKey.KEYBOARD -> R.string.terminal_key_keyboard_show
    },
)

/** The key as TalkBack says it, which reads the arrows and ⌃ as nothing or as symbols. */
@Composable
private fun TerminalRowKey.spoken(keyboardShown: Boolean): String = stringResource(
    when (this) {
        TerminalRowKey.TAB -> R.string.terminal_key_tab
        TerminalRowKey.RIGHT -> R.string.terminal_key_right_spoken
        TerminalRowKey.UP -> R.string.terminal_key_up_spoken
        TerminalRowKey.DOWN -> R.string.terminal_key_down_spoken
        TerminalRowKey.LEFT -> R.string.terminal_key_left_spoken
        TerminalRowKey.CONTROL_C -> R.string.terminal_key_control_c_spoken
        TerminalRowKey.ESCAPE -> R.string.terminal_key_escape_spoken
        TerminalRowKey.CONTROL -> R.string.terminal_key_control_spoken
        TerminalRowKey.QUIT -> R.string.terminal_key_quit_spoken
        TerminalRowKey.SPACE -> R.string.terminal_key_space
        TerminalRowKey.KEYBOARD ->
            if (keyboardShown) R.string.terminal_key_keyboard_hide else R.string.terminal_key_keyboard_show
    },
)
