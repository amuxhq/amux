package sh.amux.words

import sh.amux.uiview.AskBody
import sh.amux.uiview.AskCard
import sh.amux.uiview.AskDraft
import sh.amux.uiview.AskEvent
import sh.amux.uiview.AskSpec
import sh.amux.uiview.AskSpecBody
import sh.amux.uiview.AskTransition
import sh.amux.uiview.ChoiceSpec
import sh.amux.uiview.QuestionOptionSpec
import sh.amux.uiview.QuestionSpec

/**
 * Shared ask-card state reducer backed by Rust's `ui_view::ask_draft`
 * (`StatelessRequest.AskInit` / `StatelessRequest.AskReduce`).
 */
interface AskReducer {
    fun init(spec: AskSpec, kept: AskDraft? = null, fallback: AskTransition? = null): AskTransition
    fun reduce(
        spec: AskSpec,
        draft: AskDraft,
        event: AskEvent,
        fallback: AskTransition? = null,
    ): AskTransition
}

/**
 * Extracts the lean [AskSpec] passed to Rust's shared ask reducer
 * (`StatelessRequest.AskInit` / `AskReduce`), omitting diffs, markdown,
 * and wire answers.
 */
fun AskCard.toSpec(): AskSpec {
    val specBody = when (val b = body) {
        is AskBody.Command, is AskBody.Edit, is AskBody.Tool -> AskSpecBody.Permission
        is AskBody.Plan -> AskSpecBody.Plan
        is AskBody.Access -> AskSpecBody.Access
        is AskBody.Link -> AskSpecBody.Link(localPage = b.localPage)
        is AskBody.Question -> AskSpecBody.Question(
            b.v1.map { q ->
                QuestionSpec(
                    multiSelect = q.multiSelect,
                    allowOther = q.allowOther,
                    secret = q.secret,
                    options = q.options.map { o ->
                        val plain = o.labelRuns.joinToString("") { it.text }.ifEmpty { o.label }
                        QuestionOptionSpec(
                            label = plain,
                            hasPreview = o.preview.isNotEmpty(),
                            recommended = o.recommended,
                        )
                    },
                )
            },
        )
        is AskBody.Form -> AskSpecBody.Form(b.fields)
        AskBody.Unknown -> AskSpecBody.Unknown
    }
    return AskSpec(
        key = key,
        body = specBody,
        choices = choices.map {
            ChoiceSpec(
                outcome = it.outcome,
                primary = it.primary,
                takesNote = it.takesNote,
                refuses = it.refuses,
            )
        },
        replyInstead = replyInstead,
        defaultToNo = defaultToNo,
    )
}
