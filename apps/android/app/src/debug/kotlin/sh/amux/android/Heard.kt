package sh.amux.android

import android.graphics.Rect
import android.os.SystemClock
import android.view.MotionEvent
import android.view.View
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction
import android.view.inspector.WindowInspector
import sh.amux.testsupport.VisibleElement
import sh.amux.testsupport.VisibleFrame

/**
 * What TalkBack finds in the window in front, read and acted on through the
 * nodes it uses itself: Compose's, a drawn page's and a system view's alike.
 * What the door reports is therefore what a person using TalkBack can reach,
 * by the words they hear.
 */
internal object Heard {
    class One(private val node: AccessibilityNodeInfo, val said: VisibleElement) {
        fun focused(): Boolean = node.refresh() && node.isFocused

        /** Presses it, or what it is written on. */
        fun press(): Boolean = around().firstOrNull(::pressable)?.performAction(CLICK) == true

        /** Touches the middle of it, as TalkBack does for what takes no press by name. */
        fun touch() {
            val window = front() ?: return
            val at = Rect().also(node::getBoundsInScreen)
            val from = IntArray(2).also(window::getLocationOnScreen)
            val now = SystemClock.uptimeMillis()
            for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
                val touch = MotionEvent.obtain(
                    now, now, action, at.exactCenterX() - from[0], at.exactCenterY() - from[1], 0,
                )
                window.dispatchTouchEvent(touch)
                touch.recycle()
            }
        }

        /** Does what TalkBack offers for it under that name. */
        fun own(name: String): Boolean =
            around().firstNotNullOfOrNull { on -> on.actionList.firstOrNull { it.label?.toString() == name }?.let { on to it } }
                ?.let { (on, action) -> on.performAction(action.id) } == true

        private fun around() = generateSequence(node) { it.parent }
    }

    /** The app's windows, the one in front last. */
    fun windows(): List<View> =
        WindowInspector.getGlobalWindowViews().filter { it.isAttachedToWindow && it.visibility == View.VISIBLE }

    /** The window TalkBack reads: a dialog or a menu keeps what is under it to itself. */
    fun front(): View? = windows().let { all -> all.lastOrNull { it.hasWindowFocus() } ?: all.lastOrNull() }

    fun all(): List<One> {
        val window = front() ?: return emptyList()
        val found = mutableListOf<One>()
        root(window)?.let { read(it, window.resources.displayMetrics.density, within = null, found) }
        return found
    }

    /** The list a swipe would move: the largest there is. */
    fun list(): AccessibilityNodeInfo? {
        val lists = mutableListOf<AccessibilityNodeInfo>()
        fun look(node: AccessibilityNodeInfo) {
            if (node.isScrollable && node.isVisibleToUser) lists += node
            inside(node).forEach(::look)
        }
        front()?.let(::root)?.let(::look)
        val at = Rect()
        return lists.maxByOrNull { it.getBoundsInScreen(at); at.width() * at.height() }
    }

    private fun root(window: View): AccessibilityNodeInfo? =
        window.createAccessibilityNodeInfo()?.also { it.setQueryFromAppProcessEnabled(window, true) }

    /** A web page speaks for itself, and is asked with a script. */
    private fun inside(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
        if (node.className == "android.webkit.WebView") emptyList()
        else (0 until node.childCount).mapNotNull { node.getChild(it) }

    /**
     * Words inside something that already said them are not heard again; what
     * can be acted on in there is an element of its own.
     */
    private fun read(node: AccessibilityNodeInfo, density: Float, within: String?, into: MutableList<One>) {
        if (!node.isVisibleToUser) return
        val acts = pressable(node) || node.isEditable || node.isCheckable || node.isSelected
        val name = own(node) ?: if (acts) words(node) else null
        if (name != null && (acts || within == null || name !in within)) {
            val at = Rect().also(node::getBoundsInScreen)
            into += One(
                node,
                VisibleElement(
                    name = name,
                    value = when {
                        node.isEditable -> node.text?.toString().orEmpty().takeUnless { node.isShowingHintText }.orEmpty()
                        else -> (node.stateDescription ?: node.text.takeIf { node.contentDescription != null })?.toString()
                    },
                    role = role(node, acts),
                    frame = VisibleFrame(
                        x = at.left / density.toDouble(),
                        y = at.top / density.toDouble(),
                        width = at.width() / density.toDouble(),
                        height = at.height() / density.toDouble(),
                    ),
                    enabled = node.isEnabled,
                    selected = node.isSelected || node.isChecked,
                    open = when {
                        AccessibilityAction.ACTION_COLLAPSE in node.actionList -> true
                        AccessibilityAction.ACTION_EXPAND in node.actionList -> false
                        else -> null
                    },
                    actions = node.actionList.filter { it.label != null && it.id !in SYSTEM }.map { it.label.toString() },
                ),
            )
        }
        for (child in inside(node)) read(child, density, name ?: within, into)
    }

    /** A drawn page's nodes offer the press without saying they are clickable. */
    private fun pressable(node: AccessibilityNodeInfo): Boolean =
        node.isClickable || AccessibilityAction.ACTION_CLICK in node.actionList

    private fun own(node: AccessibilityNodeInfo): String? {
        val said = node.contentDescription ?: if (node.isEditable) node.hintText else node.text
        return said?.toString()?.trim()?.takeIf { it.isNotEmpty() }
    }

    /** What something that has no name of its own is heard as: the words on it. */
    private fun words(node: AccessibilityNodeInfo): String? {
        val said = mutableListOf<String>()
        fun hear(node: AccessibilityNodeInfo) {
            for (child in inside(node)) {
                if (pressable(child) || child.isEditable || child.isCheckable) continue
                own(child)?.let { said += it } ?: hear(child)
            }
        }
        hear(node)
        return said.distinct().joinToString(", ").takeIf { it.isNotEmpty() }
    }

    private fun role(node: AccessibilityNodeInfo, acts: Boolean): String {
        val kind = node.className?.toString().orEmpty()
        return when {
            node.isEditable -> "field"
            kind.endsWith("RadioButton") -> "radio"
            node.isCheckable -> "switch"
            acts || kind.endsWith("Button") -> "button"
            node.isHeading -> "heading"
            else -> "text"
        }
    }

    private const val CLICK = AccessibilityNodeInfo.ACTION_CLICK

    /** Named by the system or by Compose for what it does itself. */
    private val SYSTEM = setOf(
        AccessibilityAction.ACTION_CLICK.id,
        AccessibilityAction.ACTION_LONG_CLICK.id,
        AccessibilityAction.ACTION_SET_TEXT.id,
        AccessibilityAction.ACTION_IME_ENTER.id,
    )
}
