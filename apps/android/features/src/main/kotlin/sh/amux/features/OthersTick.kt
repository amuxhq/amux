package sh.amux.features

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.design.ThumbTarget
import sh.amux.words.OthersWords

/**
 * "Also pair it with winvm", ticked or not; nothing where there are no other
 * devices for it.
 */
@Composable
internal fun OthersTick(
    what: OthersWords,
    names: List<String>,
    on: Boolean,
    onChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (names.isEmpty()) return
    val colors = AmuxTheme.colors
    Row(
        // The row is the one control, so TalkBack reads the words and the
        // tick as one stop.
        modifier = modifier
            .toggleable(value = on, role = Role.Checkbox, onValueChange = onChange)
            .heightIn(min = ThumbTarget.MinSize),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Checkbox(
            checked = on,
            onCheckedChange = null,
            colors = CheckboxDefaults.colors(
                checkedColor = colors.ink,
                uncheckedColor = colors.inkMuted,
                checkmarkColor = colors.ground,
            ),
        )
        Column {
            Text(text = what.offer(names), style = AmuxTheme.typography.body, color = colors.ink)
            Text(
                text = OthersWords.whenNextOn(names),
                style = AmuxTheme.typography.caption,
                color = colors.inkMuted,
            )
        }
    }
}
