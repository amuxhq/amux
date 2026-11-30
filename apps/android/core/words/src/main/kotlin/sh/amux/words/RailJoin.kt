package sh.amux.words

import sh.amux.values.Row
import sh.amux.values.RowKind

/**
 * How a grid row joins the rail: whether the next row drawn below it is on
 * the rail too, and whether it is a subagent's step, set in under its
 * parent's text.
 */
data class RailJoin(
    val continues: Boolean = false,
    val nested: Boolean = false,
) {
    companion object {
        val NONE: RailJoin = RailJoin()

        /** The join for [row] with [next] drawn below it. */
        fun of(row: Row, next: Row?): RailJoin {
            if (!onRail(row)) return NONE
            return RailJoin(
                continues = next?.let(::onRail) ?: false,
                nested = row.parent != null,
            )
        }

        /**
         * Everything drawn on the grid hangs off the rail; what is read rather
         * than scanned — the prompt, the prose — and the rules and footers that
         * close a turn break it.
         */
        fun onRail(row: Row): Boolean = when (row.kind) {
            is RowKind.Prompt,
            is RowKind.Prose,
            is RowKind.TurnLine,
            is RowKind.EarlierWork,
            is RowKind.Compaction,
            is RowKind.Boundary,
            RowKind.Hidden,
            -> false
            else -> true
        }
    }
}
