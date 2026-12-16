package sh.amux.testsupport

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import sh.amux.appcore.AnswerView
import sh.amux.uiformat.FileLink
import sh.amux.uiformat.InlineRun
import sh.amux.uiformat.Markdown
import sh.amux.appcore.OptionView
import sh.amux.uiformat.ProseBlock
import sh.amux.uiformat.ProseItem
import sh.amux.uiformat.ProsePart
import sh.amux.appcore.QuestionView
import sh.amux.uiformat.TableAlign

/**
 * Prose as the Rust parser reads it, for screens drawn from values alone.
 *
 * Reads serde-JSON `markdown-fixtures.json` into UniFFI [Markdown] / [InlineRun]
 * values via a tiny fixture DTO so UniFFI value types stay free of
 * `kotlinx.serialization`.
 */
object MarkdownFixtures {
    @Serializable
    private data class FileLinkDto(
        val path: String,
        val line: UInt? = null,
        @SerialName("last_line") val lastLine: UInt? = null,
    ) {
        fun toValue(): FileLink = FileLink(path = path, line = line, lastLine = lastLine)
    }

    @Serializable
    private data class InlineRunDto(
        val text: String,
        val strong: Boolean = false,
        val emphasis: Boolean = false,
        val strikethrough: Boolean = false,
        val code: Boolean = false,
        val link: String? = null,
        val file: FileLinkDto? = null,
    ) {
        fun toValue(): InlineRun = InlineRun(
            text = text,
            strong = strong,
            emphasis = emphasis,
            strikethrough = strikethrough,
            code = code,
            link = link,
            file = file?.toValue(),
        )
    }

    @Serializable
    private data class LabelDto(val source: String, val runs: List<InlineRunDto>)

    @Serializable
    private data class MarkdownDto(val source: String, val blocks: List<JsonElement>)

    @Serializable
    private data class ShownDto(val name: String, val markdown: MarkdownDto)

    @Serializable
    private data class FileDto(
        val finished: List<MarkdownDto>,
        val streaming: List<MarkdownDto>,
        val labels: List<LabelDto>,
        val gallery: List<ShownDto> = emptyList(),
    )

    private val json = Json { ignoreUnknownKeys = true }

    private fun decodeRun(el: JsonElement): InlineRun =
        json.decodeFromJsonElement<InlineRunDto>(el).toValue()

    private fun decodeAlign(el: JsonElement): TableAlign = when (el.jsonPrimitive.content) {
        "Left" -> TableAlign.LEFT
        "Center" -> TableAlign.CENTER
        "Right" -> TableAlign.RIGHT
        else -> TableAlign.NONE
    }

    private fun decodeItem(el: JsonElement): ProseItem {
        val obj = el.jsonObject
        val task = obj["task"]?.let { if (it is JsonPrimitive && it.contentOrNull != null) it.boolean else null }
        val blocks = obj["blocks"]?.jsonArray?.map(::decodeBlock).orEmpty()
        return ProseItem(task = task, blocks = blocks)
    }

    private fun decodeBlock(el: JsonElement): ProseBlock {
        if (el is JsonPrimitive && el.content == "Rule") {
            return ProseBlock.Rule
        }
        val obj = el.jsonObject
        obj["Heading"]?.jsonObject?.let { p ->
            return ProseBlock.Heading(
                level = p.getValue("level").jsonPrimitive.long.toUInt(),
                text = p.getValue("text").jsonArray.map(::decodeRun),
            )
        }
        obj["Paragraph"]?.jsonObject?.let { p ->
            return ProseBlock.Paragraph(
                text = p.getValue("text").jsonArray.map(::decodeRun),
            )
        }
        obj["List"]?.jsonObject?.let { p ->
            return ProseBlock.List(
                ordered = p.getValue("ordered").jsonPrimitive.boolean,
                start = p.getValue("start").jsonPrimitive.long.toULong(),
                depth = p.getValue("depth").jsonPrimitive.long.toUInt(),
                tight = p.getValue("tight").jsonPrimitive.boolean,
                items = p.getValue("items").jsonArray.map(::decodeItem),
            )
        }
        obj["Quote"]?.jsonObject?.let { p ->
            return ProseBlock.Quote(
                blocks = p.getValue("blocks").jsonArray.map(::decodeBlock),
            )
        }
        obj["Table"]?.jsonObject?.let { p ->
            return ProseBlock.Table(
                alignments = p.getValue("alignments").jsonArray.map(::decodeAlign),
                header = p.getValue("header").jsonArray.map { cell -> cell.jsonArray.map(::decodeRun) },
                rows = p.getValue("rows").jsonArray.map { row ->
                    row.jsonArray.map { cell -> cell.jsonArray.map(::decodeRun) }
                },
            )
        }
        obj["Code"]?.jsonObject?.let { p ->
            return ProseBlock.Code(
                language = p.getValue("language").jsonPrimitive.content,
                code = p.getValue("code").jsonPrimitive.content,
                closed = p.getValue("closed").jsonPrimitive.boolean,
            )
        }
        error("unknown ProseBlock fixture: $el")
    }

    private fun MarkdownDto.toValue(): Markdown =
        Markdown(source = source, blocks = blocks.map(::decodeBlock))

    private val file: FileDto by lazy {
        val stream = MarkdownFixtures::class.java.getResourceAsStream("/markdown-fixtures.json")
            ?: error("markdown-fixtures.json is missing from the test-support resources")
        val text = stream.use { it.readBytes().decodeToString() }
        json.decodeFromString(FileDto.serializer(), text)
    }

    private val finished by lazy { file.finished.associate { it.source to it.toValue() } }
    private val streaming by lazy { file.streaming.associate { it.source to it.toValue() } }
    private val labels by lazy { file.labels.associate { it.source to it.runs.map(InlineRunDto::toValue) } }

    /**
     * The markdown gallery: every form a reply or a file can take, by name
     * and in order, for a screen that draws them all.
     */
    val gallery: List<Pair<String, Markdown>> by lazy { file.gallery.map { it.name to it.markdown.toValue() } }

    /** [source] parsed; [streaming] for text still being written. A text not listed fails, naming the list. */
    fun parsed(source: String, streaming: Boolean = false): Markdown =
        (if (streaming) this.streaming else finished)[source]
            ?: error(
                "${quoted(source)} is not in the markdown fixtures: add it to " +
                    "crates/ios-tools/src/markdown_fixtures.rs and run " +
                    "`cargo run -p ios-tools -- markdown-fixtures`",
            )

    /** A label read for its inline markdown. One with no markup in it is its words; one with markup must be listed. */
    fun runs(label: String): List<InlineRun> {
        labels[label]?.let { return it }
        if (label.isEmpty()) return emptyList()
        check(label.none { it in "`*~[]<>\\" }) {
            "${quoted(label)} is not in the markdown fixtures' labels: add it to " +
                "crates/ios-tools/src/markdown_fixtures.rs and run " +
                "`cargo run -p ios-tools -- markdown-fixtures`"
        }
        return listOf(words(label))
    }

    private fun quoted(text: String): String = "\"" + text.replace("\n", "\\n") + "\""
}

/** A row's words, parsed, from the fixtures. */
fun prosePart(source: String, streaming: Boolean = false): ProsePart =
    ProsePart.Text(MarkdownFixtures.parsed(source, streaming))

/**
 * Words with no markup in them, as the one paragraph they parse to: a test's
 * sentence that is not drawn for its styling. Anything with markup comes from
 * [MarkdownFixtures].
 */
fun plainMarkdown(words: String): Markdown =
    Markdown(
        source = words,
        blocks = if (words.isEmpty()) emptyList() else listOf(ProseBlock.Paragraph(listOf(words(words)))),
    )

/** [text] in no style. */
fun words(text: String): InlineRun =
    InlineRun(text = text, strong = false, emphasis = false, strikethrough = false, code = false, link = null)

/** A question as a story writes it, its words read from the fixtures. */
fun QuestionView(
    header: String,
    question: String,
    multiSelect: Boolean,
    options: List<OptionView>,
    allowOther: Boolean,
    secret: Boolean,
): QuestionView = QuestionView(
    header = header,
    question = question,
    headerRuns = MarkdownFixtures.runs(header),
    questionRuns = MarkdownFixtures.runs(question),
    multiSelect = multiSelect,
    options = options,
    allowOther = allowOther,
    secret = secret,
)

/** An option as a story writes it, its words read from the fixtures. */
fun OptionView(label: String, description: String, preview: String, recommended: Boolean): OptionView =
    OptionView(
        label = label,
        description = description,
        preview = preview,
        recommended = recommended,
        labelRuns = MarkdownFixtures.runs(label),
        descriptionRuns = MarkdownFixtures.runs(description),
    )

/** An answer as a story writes it, its picks read from the fixtures. */
fun AnswerView(
    picked: List<String>,
    hidden: Boolean,
    skipped: Boolean,
    note: String? = null,
    other: String? = null,
): AnswerView = AnswerView(
    picked = picked,
    pickedRuns = picked.map(MarkdownFixtures::runs),
    other = other,
    hidden = hidden,
    note = note,
    skipped = skipped,
)
