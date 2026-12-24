package sh.amux.features

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.view.View
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import sh.amux.appcore.FieldId
import sh.amux.appphone.PhoneIntent
import sh.amux.appphone.PhonePlace
import sh.amux.bridge.DrawnBar
import sh.amux.bridge.DrawnField
import sh.amux.bridge.DrawnPage
import sh.amux.bridge.PageHost
import sh.amux.drawn.PageMenu
import sh.amux.drawn.PageView

/**
 * The pages the core's own toolkit draws. Each is kept, with its view, for as
 * long as its place is there, so that one come back to is as it was left:
 * scrolled, unfolded, searched.
 */
@Stable
class DrawnPages(
    private val context: Context,
    private val make: (PhonePlace, PageHost) -> DrawnPage?,
    private val send: (PhoneIntent) -> Unit,
) {
    private val kept = HashMap<String, Drawn>()

    /** What stands in a place, which is this page's [name]'s alone; none where this app draws it itself. */
    internal fun of(name: String, place: PhonePlace): Drawn? =
        kept[name] ?: Drawn(send).takeIf { it.begins(context) { host -> make(place, host) } }?.also { kept[name] = it }

    /** Whether the toolkit draws what stands in a place. */
    fun draws(name: String, place: PhonePlace) = of(name, place) != null

    /** Its place is there no more. */
    fun forget(name: String) {
        val gone = kept.remove(name) ?: return
        // Whoever shows it still speaks to it while its view is taken off.
        val destroy = { Handler(Looper.getMainLooper()).post(gone.page::destroy) }
        if (!gone.view.isAttachedToWindow) {
            destroy()
            return
        }
        gone.view.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(view: View) = Unit

            override fun onViewDetachedFromWindow(view: View) {
                view.removeOnAttachStateChangeListener(this)
                destroy()
            }
        })
    }

    /** Lets go of those whose name is none of these. */
    internal fun keep(names: Set<String>) = (kept.keys - names).forEach(::forget)
}

/** One such page, and what it has its app do. */
@Stable
internal class Drawn(private val send: (PhoneIntent) -> Unit) : PageHost {
    lateinit var page: DrawnPage
        private set
    lateinit var view: PageView
        private set

    /** The places it has for the app's fields. */
    var fields by mutableStateOf(emptyList<DrawnField>())
        private set

    /** What the bar over it has. */
    var bar by mutableStateOf<DrawnBar?>(null)
        private set

    /** What is on it goes under the bar over it. */
    var scrolled by mutableStateOf(false)
        private set

    var menu by mutableStateOf<PageMenu?>(null)

    /** What is around it, while it is on screen. */
    var around: Around? = null

    interface Around {
        fun opens(url: String)

        fun picks(photos: Boolean, into: FieldId)

        fun clears(field: FieldId)

        /** Before the page is drawn with places for them. */
        fun writesIn(fields: List<DrawnField>)

        fun finishesWriting()

        fun reports()

        fun leavesField()
    }

    fun begins(context: Context, make: (PageHost) -> DrawnPage?): Boolean {
        page = make(this) ?: return false
        view = PageView(context, page.view().toLong(), page).also {
            it.openMenu = { menu = it }
            it.scrolled = { scrolled = it }
        }
        return true
    }

    override fun does(intent: PhoneIntent) = send(intent)

    override fun opens(url: String) = around?.opens(url) ?: Unit

    override fun picks(photos: Boolean, field: FieldId) = around?.picks(photos, field) ?: Unit

    // Its pages pick from a menu.
    override fun attaches(field: FieldId) = Unit

    override fun clears(field: FieldId) = around?.clears(field) ?: Unit

    override fun bar(bar: DrawnBar) {
        this.bar = bar
    }

    override fun writesIn(fields: List<DrawnField>) {
        this.fields = fields
        around?.writesIn(fields)
    }

    override fun finishesWriting() = around?.finishesWriting() ?: Unit

    override fun reports() = around?.reports() ?: Unit

    override fun leavesField() = around?.leavesField() ?: Unit
}
