package sh.amux.features

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import sh.amux.appcore.Act
import sh.amux.appcore.AnswerOffer
import sh.amux.appcore.AskField
import sh.amux.appcore.AsksAct
import sh.amux.appcore.AsksView
import sh.amux.appcore.ChatId
import sh.amux.appcore.FormEntry
import sh.amux.appcore.FormFieldView
import sh.amux.appcore.GivenView
import sh.amux.appcore.Offer
import sh.amux.appcore.OfferView
import sh.amux.appcore.PickOffer
import sh.amux.appcore.QuestionOffers
import sh.amux.appcore.QuestionsView
import sh.amux.appcore.Why
import sh.amux.appcore.Edit
import sh.amux.appcore.Words
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.testsupport.OptionView
import sh.amux.testsupport.QuestionView
import sh.amux.uistate.AgentKey
import sh.amux.appcore.AskBody
import sh.amux.appcore.AskCard
import sh.amux.appcore.AskEvent
import sh.amux.appcore.AskMode
import sh.amux.appcore.CardState
import sh.amux.appcore.Choice
import sh.amux.appcore.ChoiceOutcome
import sh.amux.appcore.FormField
import sh.amux.appcore.FormFieldKind
import sh.amux.appcore.FormValue
import sh.amux.appcore.QuestionAnswerSummary
import sh.amux.wire.ByteKey
import sh.amux.wire.Kind

/** Asks drawn from the core's views: every button presses what the core offers. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class CoreAskTest {
    @get:Rule
    val compose = createComposeRule()

    private val chat = ChatId(profile = ByteKey(byteArrayOf(1)), agent = AgentKey(host = ByteKey(byteArrayOf(2)), agent = ByteKey(byteArrayOf(3))))
    private val pressed = mutableListOf<Offer>()
    private val acted = mutableListOf<Act>()

    /** An offer told apart from the others by its number. */
    private fun offer(n: Int): Offer = OfferView.Ready(Act.Asks(chat, AsksAct.Do("ask", AskEvent.GoToStep(n.toUInt()))))

    private fun card(body: AskBody, choices: List<Choice>) = AskCard(
        kind = Kind.CLAUDE,
        key = "ask",
        itemKey = "item",
        position = 1u,
        count = 1u,
        body = body,
        choices = choices,
        replyInstead = false,
        stopsTurn = true,
        defaultToNo = false,
        state = CardState.Open,
    )

    private fun asks(card: AskCard, main: AnswerOffer? = null, questions: QuestionsView? = null, form: List<FormFieldView> = emptyList()) = AsksView(
        card = card,
        mode = AskMode.NORMAL,
        main = main,
        others = emptyList(),
        refusals = emptyList(),
        refuse = OfferView.Hidden,
        note = null,
        reply = offer(90),
        replying = null,
        switch = null,
        link = null,
        questions = questions,
        form = form,
        back = OfferView.Hidden,
        resend = OfferView.Hidden,
        discard = OfferView.Hidden,
        takesKeys = false,
        byReturn = OfferView.Hidden,
        byEscape = OfferView.Hidden,
    )

    private fun draw(asks: AsksView) {
        compose.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                CoreAsk(chat = chat, asks = asks, stop = OfferView.Hidden, press = { pressed += it }, act = { acted += it })
            }
        }
    }

    private fun question(n: Int, summary: QuestionAnswerSummary = QuestionAnswerSummary.Unanswered) = QuestionOffers(
        options = listOf(PickOffer(picked = false, pick = offer(n * 10 + 1), look = OfferView.Hidden), PickOffer(picked = true, pick = offer(n * 10 + 2), look = OfferView.Hidden)),
        preview = null,
        other = GivenView(rev = 1u, words = Words(text = "", files = emptyList())),
        somethingElse = OfferView.Hidden,
        note = null,
        addNote = offer(n * 10 + 3),
        summary = summary,
        go = offer(n * 10 + 4),
        next = OfferView.Disabled(Why.NothingAnswered),
        skip = offer(n * 10 + 5),
    )

    @Test
    fun theQuestionInFrontPicksSkipsAndWritesAsTheCoreOffers() {
        val asked = listOf(
            QuestionView(header = "Suite", question = "Which suite?", multiSelect = false, options = listOf(OptionView("unit", "", "", false), OptionView("full", "", "", false)), allowOther = true, secret = false),
            QuestionView(header = "When", question = "When?", multiSelect = false, options = listOf(OptionView("now", "", "", false), OptionView("later", "", "", false)), allowOther = true, secret = false),
        )
        val questions = QuestionsView(
            step = 0u,
            reviewing = false,
            pickingAnswers = false,
            each = listOf(question(1), question(2, QuestionAnswerSummary.Skipped)),
            send = offer(80),
            skipAll = offer(81),
            review = offer(82),
        )
        draw(asks(card(AskBody.Question(asked), emptyList()), questions = questions))
        compose.onNodeWithTag(AskReviewTags.askOption(0)).performClick()
        compose.onNodeWithTag(AskReviewTags.ASK_SKIP).performClick()
        compose.onNodeWithTag(AskReviewTags.askStep(1)).performClick()
        compose.onNodeWithTag(AskReviewTags.ASK_STEP_REVIEW).performClick()
        compose.onNodeWithTag(AskReviewTags.askAddNote(0)).performClick()
        compose.onNodeWithTag(AskReviewTags.ASK_REPLY_LINK).performClick()
        assertEquals(listOf(offer(11), offer(15), offer(24), offer(82), offer(13), offer(90)), pressed)
        compose.onNodeWithTag(AskReviewTags.ASK_NEXT).assertIsNotEnabled()
        compose.onNodeWithTag(AskReviewTags.ASK_OTHER_INPUT).performTextInput("both")
        assertEquals(Act.Asks(chat, AsksAct.Typed("ask", AskField.Other(0u), Edit(1uL, 0u, 0u, Words("both", emptyList())))), acted.last())
    }

    @Test
    fun allTheAnswersGoTogetherFromTheReview() {
        val asked = listOf(
            QuestionView(header = "", question = "Which?", multiSelect = false, options = listOf(OptionView("a", "", "", false), OptionView("b", "", "", false)), allowOther = false, secret = false),
            QuestionView(header = "", question = "Why?", multiSelect = false, options = listOf(OptionView("c", "", "", false), OptionView("d", "", "", false)), allowOther = false, secret = false),
        )
        val questions = QuestionsView(
            step = 0u,
            reviewing = true,
            pickingAnswers = false,
            each = listOf(question(1, QuestionAnswerSummary.Skipped), question(2, QuestionAnswerSummary.Skipped)),
            send = offer(80),
            skipAll = OfferView.Hidden,
            review = offer(82),
        )
        draw(asks(card(AskBody.Question(asked), emptyList()), questions = questions))
        compose.onNodeWithTag(AskReviewTags.askReview(1)).performClick()
        compose.onNodeWithTag(AskReviewTags.ASK_SEND).performClick()
        assertEquals(listOf(offer(24), offer(80)), pressed)
    }

    @Test
    fun aFormsFieldsAreTheCoresAndItsSubmitIsTheMainAnswer() {
        val fields = listOf(
            FormField(name = "retries", title = "Retries", description = "", required = true, kind = FormFieldKind.Text(minLength = null, maxLength = null), initial = FormValue.Text("")),
            FormField(name = "dry", title = "Dry run", description = "", required = false, kind = FormFieldKind.Toggle, initial = FormValue.Toggle(false)),
        )
        val choices = listOf(
            Choice(ChoiceOutcome.Submit, primary = true, takesNote = false, refuses = false),
            Choice(ChoiceOutcome.Decline, primary = false, takesNote = false, refuses = true),
        )
        val form = listOf(
            FormFieldView(entry = FormEntry.Text(GivenView(rev = 4u, words = Words("", emptyList()))), problem = null),
            FormFieldView(entry = FormEntry.Toggle(on = false, turn = offer(5)), problem = null),
        )
        val submit = AnswerOffer(outcome = ChoiceOutcome.Submit, press = offer(6))
        draw(asks(card(AskBody.Form(server = "deploy", message = "Configure", fields = fields), choices), main = submit, form = form))
        compose.onNodeWithTag(AskReviewTags.askField("dry")).performClick()
        compose.onNodeWithTag(AskReviewTags.ASK_SUBMIT).assertIsDisplayed().performClick()
        assertEquals(listOf(offer(5), offer(6)), pressed)
        compose.onNodeWithTag(AskReviewTags.askField("retries")).performTextInput("3")
        assertEquals(Act.Asks(chat, AsksAct.Typed("ask", AskField.Form(0u), Edit(4uL, 0u, 0u, Words("3", emptyList())))), acted.last())
    }
}
