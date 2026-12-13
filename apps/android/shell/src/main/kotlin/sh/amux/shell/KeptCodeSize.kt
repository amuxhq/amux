package sh.amux.shell

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import sh.amux.features.CodeSize

private const val CODE_PREFS = "code"
private const val SIZE = "size"

/** The size code is drawn at on this phone, kept across launches. */
@Composable
internal fun rememberKeptCodeSize(): CodeSize {
    val context = LocalContext.current
    return remember(context) {
        val prefs = context.getSharedPreferences(CODE_PREFS, Context.MODE_PRIVATE)
        CodeSize(initial = prefs.getFloat(SIZE, CodeSize.DEFAULT), keep = { prefs.edit().putFloat(SIZE, it).apply() })
    }
}
