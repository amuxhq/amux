package sh.amux.features

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import sh.amux.design.AmuxTheme
import sh.amux.design.Space
import sh.amux.appcore.AskBody

/** Why an agent wants wider access, and what it would read, write and reach. */
@Composable
internal fun AccessFacts(access: AskBody.Access) {
    val colors = AmuxTheme.colors
    if (access.reason.isNotEmpty()) {
        AskWhyText(text = access.reason)
    }
    val hasFacts = access.write.isNotEmpty() || access.read.isNotEmpty() || access.network
    if (hasFacts) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(AmuxTheme.metrics.controlRadius))
                .background(colors.sunken)
                .padding(horizontal = Space.m, vertical = Space.s),
            verticalArrangement = Arrangement.spacedBy(Space.s),
        ) {
            access.write.forEach { path ->
                AccessFactRow(label = stringResource(R.string.ask_access_write_to), value = path)
            }
            access.read.forEach { path ->
                AccessFactRow(label = stringResource(R.string.ask_access_read), value = path)
            }
            if (access.network) {
                val hostText = if (access.hosts.isEmpty()) {
                    stringResource(R.string.ask_access_any_host)
                } else {
                    access.hosts.joinToString(", ")
                }
                AccessFactRow(
                    label = stringResource(R.string.ask_access_network),
                    value = hostText,
                )
            }
        }
    }
}

@Composable
private fun AccessFactRow(
    label: String,
    value: String,
) {
    val colors = AmuxTheme.colors
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.s),
    ) {
        Text(
            text = label,
            style = AmuxTheme.typography.body,
            color = colors.ink,
        )
        Spacer(modifier = Modifier.weight(1f))
        Text(
            text = value,
            style = AmuxTheme.typography.monoSmall,
            color = colors.inkMuted,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.End,
        )
    }
}
