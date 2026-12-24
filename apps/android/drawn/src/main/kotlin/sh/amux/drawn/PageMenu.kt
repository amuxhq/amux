package sh.amux.drawn

import android.graphics.RectF

/** A menu a page asks for, and the place on the page it is of. Made from Rust. */
class PageMenu(left: Float, top: Float, right: Float, bottom: Float, val round: Float) {
    val of = RectF(left, top, right, bottom)

    /** Where across the page the finger is that holds what it is of. */
    var finger: Float? = null
        internal set

    sealed interface Entry

    data object Line : Entry

    /** What the items after it are, up to the next line or title. */
    class Title(val said: String) : Entry

    /** One to choose, told back by its [number]. */
    class Item(
        val number: Int,
        val name: String,
        /** More on it, or why it is [off]. */
        val under: String?,
        val off: Boolean,
        val ticked: Boolean,
        /** It deletes something, or is to be chosen with care. */
        val warns: Boolean,
    ) : Entry

    class Under(val name: String, val menu: PageMenu) : Entry

    private val all = mutableListOf<Entry>()
    val entries: List<Entry> get() = all

    fun line() {
        all += Line
    }

    fun title(said: String) {
        all += Title(said)
    }

    fun item(number: Int, name: String, under: String?, off: Boolean, ticked: Boolean, warns: Boolean) {
        all += Item(number, name, under, off, ticked, warns)
    }

    fun under(name: String): PageMenu =
        PageMenu(of.left, of.top, of.right, of.bottom, round).also { all += Under(name, it) }
}
