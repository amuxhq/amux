package sh.amux.drawn

import android.graphics.RectF

/** A menu a page asks for, and the place on the page it is of. Made from Rust. */
class PageMenu(left: Float, top: Float, right: Float, bottom: Float, val round: Float) {
    val of = RectF(left, top, right, bottom)

    sealed interface Entry

    data object Line : Entry

    /** One to choose, told back by its [number]. It is dimmed where [off] says why it cannot be. */
    class Item(val number: Int, val name: String, val off: String?, val ticked: Boolean) : Entry

    class Under(val name: String, val menu: PageMenu) : Entry

    private val all = mutableListOf<Entry>()
    val entries: List<Entry> get() = all

    fun line() {
        all += Line
    }

    fun item(number: Int, name: String, off: String?, ticked: Boolean) {
        all += Item(number, name, off, ticked)
    }

    fun under(name: String): PageMenu =
        PageMenu(of.left, of.top, of.right, of.bottom, round).also { all += Under(name, it) }
}
