package sh.amux.features

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToIndex
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import sh.amux.appvalues.ActOutcome
import sh.amux.appvalues.ChatDelta
import sh.amux.appvalues.Draft
import sh.amux.appvalues.KeysMoved
import sh.amux.appvalues.PageOutcome
import sh.amux.appvalues.ReviewChange
import sh.amux.appvalues.ReviewChoice
import sh.amux.appvalues.ReviewOutcome
import sh.amux.appvalues.SendOutcome
import sh.amux.core.runtime.ChatModel
import sh.amux.core.runtime.ChatSource
import sh.amux.core.runtime.RuntimeFailure
import sh.amux.design.AmuxTheme
import sh.amux.design.Appearance
import sh.amux.uistate.InputState
import sh.amux.uiview.FileLink
import sh.amux.uiview.FilePage
import sh.amux.uiview.FileStatus
import sh.amux.uiview.FormValue
import sh.amux.uiview.LineKind
import sh.amux.uiview.Overview
import sh.amux.uiview.QuestionResponse
import sh.amux.uiview.ReviewAnchor
import sh.amux.uiview.ReviewCodeLine
import sh.amux.uiview.ReviewContextAsk
import sh.amux.uiview.ReviewFileHead
import sh.amux.uiview.ReviewFilePatch
import sh.amux.uiview.ReviewGap
import sh.amux.uiview.ReviewHeader
import sh.amux.uiview.ReviewHunkHead
import sh.amux.uiview.ReviewPage
import sh.amux.uiview.ReviewPagePatch
import sh.amux.uiview.ReviewRow
import sh.amux.uiview.ReviewRowOf
import sh.amux.uiview.ReviewRun
import sh.amux.uiview.ReviewView
import sh.amux.uiview.ReviewViewTab
import sh.amux.uiview.Row
import sh.amux.uiview.SettingChange
import sh.amux.uiview.TokenKind
import sh.amux.wire.BlobRef
import sh.amux.wire.ByteKey
import java.io.File

/**
 * Repeatable Compose + ReviewSession performance benchmark on a large 120-file /
 * ~18,600-row diff (matching the Mac & iOS review benchmarks).
 *
 * Runs only when `AMUX_ANDROID_REVIEW_PERF` is set (to an output markdown path or "1"):
 *
 *   AMUX_ANDROID_REVIEW_PERF=target/bench/review-android-baseline.md \
 *     scripts/buck2 test //apps/android/features:unit -- --tests sh.amux.features.ReviewPerfTest
 */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "w412dp-h915dp-xxhdpi")
class ReviewPerfTest {
    @get:Rule
    val composeRule = createComposeRule()

    @Test
    fun largeReviewPerformance() {
        val target = System.getenv("AMUX_ANDROID_REVIEW_PERF")
        if (target.isNullOrEmpty()) return

        val workload = buildWorkload(files = 120, foldedCount = 5)
        val results = mutableListOf<MetricRow>()

        fun record(name: String, metric: String, values: List<Double>, unit: String) {
            if (values.isEmpty()) return
            val sorted = values.sorted()
            val med = sorted[sorted.size / 2]
            val max = sorted.last()
            results += MetricRow(name, metric, med, max, unit, values.size)
        }

        // 1. ReviewSession.apply(patch) micro-benchmark (single-file fold 5x).
        run {
            val scope = TestScope(StandardTestDispatcher())
            val source = BenchChatSource(workload.page)
            val model = ChatModel(source, scope)
            model.openReviewPage()
            val firstPath = workload.firstPath
            val fullFirst = workload.fileRowsByPath.getValue(firstPath)
            val foldedHead = foldHead(fullFirst.first(), folded = true)
            val openHead = foldHead(fullFirst.first(), folded = false)

            fun deltaOf(patch: ReviewPagePatch) = ChatDelta(
                chat = 0uL,
                rows = emptyList(),
                keys = KeysMoved.Reload(emptyList()),
                reviewPatch = patch,
            )

            // Warmup JIT.
            model.apply(deltaOf(singleFilePatch(workload.page, firstPath, listOf(foldedHead))))
            model.apply(deltaOf(singleFilePatch(workload.page, firstPath, listOf(openHead) + fullFirst.drop(1))))

            val patchTimes = mutableListOf<Double>()
            for (i in 0 until 5) {
                val rows = if (i % 2 == 0) listOf(foldedHead) else listOf(openHead) + fullFirst.drop(1)
                val patch = singleFilePatch(workload.page, firstPath, rows)
                val t0 = System.nanoTime()
                model.apply(deltaOf(patch))
                patchTimes += (System.nanoTime() - t0) / 1_000_000.0
            }
            record("session.apply(fold patch)", "latency", patchTimes, "ms")
        }

        // 2. Initial Compose render & layout of ReviewScreen.
        var state by mutableStateOf(ReviewScreenState(page = workload.page))
        val openStart = System.nanoTime()
        composeRule.setContent {
            AmuxTheme(appearance = Appearance.Light, photographed = true) {
                ReviewScreen(state = state, onAction = {})
            }
        }
        composeRule.waitForIdle()
        val initialMs = (System.nanoTime() - openStart) / 1_000_000.0
        record("initial render", "time to drawn", listOf(initialMs), "ms")

        val listNode = composeRule.onNode(hasScrollToIndexAction())
        val totalRows = workload.page.rows.size

        // 3. Smooth scroll (40 steps of +15 items).
        val scrollTimes = mutableListOf<Double>()
        for (step in 1..40) {
            val targetIdx = (step * 15).coerceAtMost(totalRows - 1)
            val t0 = System.nanoTime()
            listNode.performScrollToIndex(targetIdx)
            composeRule.waitForIdle()
            scrollTimes += (System.nanoTime() - t0) / 1_000_000.0
        }
        record("smooth scroll (40 steps)", "per-step time", scrollTimes, "ms")
        record("smooth scroll (40 steps)", "total work", listOf(scrollTimes.sum()), "ms")
        record("smooth scroll (40 steps)", "steps over 16.7ms", listOf(scrollTimes.count { it > 16.7 }.toDouble()), "count")
        record("smooth scroll (40 steps)", "hitches (>50ms)", listOf(scrollTimes.count { it > 50.0 }.toDouble()), "count")

        // 4. Large file jumps (50% -> 95% -> 10% -> 75% -> 0%).
        val jumpFractions = listOf(0.50, 0.95, 0.10, 0.75, 0.0)
        val jumpTimes = mutableListOf<Double>()
        for (frac in jumpFractions) {
            val targetIdx = ((totalRows - 1) * frac).toInt().coerceIn(0, totalRows - 1)
            val t0 = System.nanoTime()
            listNode.performScrollToIndex(targetIdx)
            composeRule.waitForIdle()
            jumpTimes += (System.nanoTime() - t0) / 1_000_000.0
        }
        record("large jump (5x)", "step time", jumpTimes, "ms")
        record("large jump (5x)", "hitches (>50ms)", listOf(jumpTimes.count { it > 50.0 }.toDouble()), "count")

        // 5. Single-file fold / unfold (5x on file 0).
        listNode.performScrollToIndex(0)
        composeRule.waitForIdle()
        val firstRows = workload.fileRowsByPath.getValue(workload.firstPath)
        val foldedPage = buildPageWithFile0(workload.page, firstRows.size, listOf(foldHead(firstRows.first(), true)))
        val openPage = workload.page
        val foldTimes = mutableListOf<Double>()
        for (i in 0 until 5) {
            val next = if (i % 2 == 0) foldedPage else openPage
            val t0 = System.nanoTime()
            state = state.copy(page = next)
            composeRule.waitForIdle()
            foldTimes += (System.nanoTime() - t0) / 1_000_000.0
        }
        state = state.copy(page = openPage)
        composeRule.waitForIdle()
        record("toggle file fold (5x)", "recompose + layout", foldTimes, "ms")
        record("toggle file fold (5x)", "hitches (>50ms)", listOf(foldTimes.count { it > 50.0 }.toDouble()), "count")

        // 6. Selection tap/extend (20x changing state.selected on visible lines).
        val selTimes = mutableListOf<Double>()
        for (i in 0 until 20) {
            val lineIdx = 2 + (i % 15)
            val range = if (i % 2 == 0) lineIdx..lineIdx else lineIdx..(lineIdx + 4)
            val anchor = ReviewAnchor(commit = "5555", path = workload.firstPath, start = range.first.toUInt(), end = range.last.toUInt())
            val t0 = System.nanoTime()
            state = state.copy(selected = range, anchor = anchor)
            composeRule.waitForIdle()
            selTimes += (System.nanoTime() - t0) / 1_000_000.0
        }
        state = state.copy(selected = null, anchor = null)
        composeRule.waitForIdle()
        record("selection tap/extend (20x)", "recompose + layout", selTimes, "ms")
        record("selection tap/extend (20x)", "total work", listOf(selTimes.sum()), "ms")
        record("selection tap/extend (20x)", "hitches (>50ms)", listOf(selTimes.count { it > 50.0 }.toDouble()), "count")

        // 7. Files menu open + pick file jump (5x across the 120-file diff).
        val targetIndices = listOf(60, 114, 12, 90, 0)
        val menuOpenTimes = mutableListOf<Double>()
        val fileJumpTimes = mutableListOf<Double>()
        for (idx in targetIndices) {
            val path = "crates/module_%02d/src/file_%03d.rs".format(idx / 6, idx)
            val tOpen = System.nanoTime()
            composeRule.onNodeWithTag(ReviewTags.FILES).performClick()
            composeRule.waitForIdle()
            menuOpenTimes += (System.nanoTime() - tOpen) / 1_000_000.0

            composeRule.onNodeWithTag(ReviewTags.FILES_MENU).performScrollToIndex(idx)
            composeRule.waitForIdle()

            val tJump = System.nanoTime()
            composeRule.onNodeWithTag(ReviewTags.filesItem(path)).performClick()
            composeRule.waitForIdle()
            fileJumpTimes += (System.nanoTime() - tJump) / 1_000_000.0
        }
        record("files menu open (5x)", "compose + layout", menuOpenTimes, "ms")
        record("files menu open (5x)", "hitches (>50ms)", listOf(menuOpenTimes.count { it > 50.0 }.toDouble()), "count")
        record("file selector jump (5x)", "dismiss + jump", fileJumpTimes, "ms")
        record("file selector jump (5x)", "hitches (>50ms)", listOf(fileJumpTimes.count { it > 50.0 }.toDouble()), "count")

        // Render Markdown report.
        val sb = StringBuilder()
        sb.appendLine("### Android Review UI Benchmark (`//apps/android/features:unit` / Robolectric Compose)")
        sb.appendLine()
        sb.appendLine("- **Workload**: 120 files (115 open, 5 folded), ${workload.page.rows.size} composed rows, 412×915dp xxhdpi")
        sb.appendLine()
        sb.appendLine("| Case | Metric | Median | Max | Unit | Samples |")
        sb.appendLine("| --- | --- | ---: | ---: | --- | ---: |")
        for (r in results) {
            val med = if (r.unit == "count") "%.0f".format(r.median) else "%.1f".format(r.median)
            val mx = if (r.unit == "count") "%.0f".format(r.max) else "%.1f".format(r.max)
            sb.appendLine("| `${r.name}` | ${r.metric} | $med | $mx | ${r.unit} | ${r.samples} |")
        }
        val report = sb.toString()
        println("\n$report")
        if (target != "1") {
            val file = File(target)
            file.parentFile?.mkdirs()
            file.writeText(report)
        }
    }

    private data class MetricRow(
        val name: String,
        val metric: String,
        val median: Double,
        val max: Double,
        val unit: String,
        val samples: Int,
    )

    private data class Workload(
        val page: ReviewPage,
        val fileRowsByPath: Map<String, List<ReviewRow>>,
        val firstPath: String,
    )

    private fun foldHead(row: ReviewRow, folded: Boolean): ReviewRow {
        val head = (row.of as ReviewRowOf.File).v1
        return row.copy(of = ReviewRowOf.File(head.copy(folded = folded)))
    }

    private fun singleFilePatch(page: ReviewPage, path: String, rows: List<ReviewRow>): ReviewPagePatch =
        ReviewPagePatch(
            header = page.header,
            banners = page.banners,
            empty = page.empty,
            toFetch = page.toFetch,
            opening = false,
            files = listOf(ReviewFilePatch(path = path, rows = rows)),
        )

    private fun buildPageWithFile0(page: ReviewPage, oldFile0Count: Int, newFile0Rows: List<ReviewRow>): ReviewPage {
        val nextRows = ArrayList<ReviewRow>(page.rows.size - oldFile0Count + newFile0Rows.size)
        nextRows.addAll(newFile0Rows)
        nextRows.addAll(page.rows.subList(oldFile0Count, page.rows.size))
        return page.copy(rows = nextRows)
    }

    private fun buildWorkload(files: Int, foldedCount: Int): Workload {
        val allRows = ArrayList<ReviewRow>(20_000)
        val byPath = LinkedHashMap<String, List<ReviewRow>>(files)
        var totalAdded = 0u
        var totalRemoved = 0u
        val kinds = listOf(
            TokenKind.KEYWORD, TokenKind.PLAIN, TokenKind.FUNCTION, TokenKind.PLAIN,
            TokenKind.TYPE, TokenKind.PLAIN, TokenKind.STRING, TokenKind.COMMENT,
        )

        for (f in 0 until files) {
            val dir = "crates/module_%02d/src".format(f / 6)
            val path = "$dir/file_%03d.rs".format(f)
            val folded = f >= files - foldedCount
            val added = 110u
            val removed = 32u
            totalAdded += added
            totalRemoved += removed

            val headRow = ReviewRow(
                key = "f/$path",
                of = ReviewRowOf.File(
                    ReviewFileHead(
                        path = path,
                        oldPath = null,
                        status = if (f % 10 == 0) FileStatus.ADDED else FileStatus.MODIFIED,
                        added = added,
                        removed = removed,
                        binary = false,
                        language = "rust",
                        flags = emptyList(),
                        folded = folded,
                        changedSinceLast = f % 4 == 0,
                        inChange = true,
                        comments = if (f % 20 == 0) 1u else 0u,
                        outline = emptyList(),
                    ),
                ),
            )

            val fileRows = ArrayList<ReviewRow>(170)
            fileRows.add(headRow)
            for (h in 0 until 3) {
                val start = (h * 60 + 1).toUInt()
                fileRows.add(
                    ReviewRow(
                        key = "h/$path/$h",
                        of = ReviewRowOf.Hunk(
                            ReviewHunkHead(
                                path = path,
                                oldCommit = "bbbb",
                                oldStart = start,
                                newStart = start,
                                scope = listOf("impl Engine$f", "fn process_batch_$h"),
                            ),
                        ),
                    ),
                )
                for (l in 0 until 52) {
                    val lineNo = start + l.toUInt()
                    val kind = when {
                        l % 5 == 0 -> LineKind.REMOVED
                        l % 5 == 4 -> LineKind.CONTEXT
                        else -> LineKind.ADDED
                    }
                    val text = "    let value_$l = compute_review_metric(ctx, batch_$h, ${f * 100 + l}); // token"
                    val len = text.toByteArray(Charsets.UTF_8).size
                    val runs = ArrayList<ReviewRun>(10)
                    var pos = 0
                    var k = 0
                    while (pos < len) {
                        val step = minOf(10, len - pos)
                        runs.add(
                            ReviewRun(
                                len = step.toUInt(),
                                kind = kinds[k % kinds.size],
                                changed = kind != LineKind.CONTEXT && k == 3,
                            ),
                        )
                        pos += step
                        k += 1
                    }
                    fileRows.add(
                        ReviewRow(
                            key = "l/$path/$h/$l",
                            of = ReviewRowOf.Line(
                                ReviewCodeLine(
                                    path = path,
                                    kind = kind,
                                    oldLine = if (kind == LineKind.ADDED) null else lineNo,
                                    newLine = if (kind == LineKind.REMOVED) null else lineNo,
                                    text = text,
                                    runs = runs,
                                    commented = f % 20 == 0 && h == 0 && l == 5,
                                    extra = false,
                                ),
                            ),
                        ),
                    )
                }
                if (h < 2) {
                    fileRows.add(
                        ReviewRow(
                            key = "g/$path/$h",
                            of = ReviewRowOf.Gap(
                                ReviewGap(
                                    path = path,
                                    hidden = 24u,
                                    up = ReviewContextAsk(
                                        path = path,
                                        commit = "5555",
                                        start = start + 52u,
                                        end = start + 60u,
                                        definition = null,
                                    ),
                                    down = null,
                                    loading = false,
                                ),
                            ),
                        ),
                    )
                }
            }
            byPath[path] = fileRows
            if (folded) allRows.add(headRow) else allRows.addAll(fileRows)
        }

        val header = ReviewHeader(
            baseBranch = "main",
            baseCommit = "bbbb",
            snapshot = "5555",
            view = ReviewView.ALL,
            comparedWith = "bbbb",
            comparedBase = "",
            views = listOf(ReviewViewTab(ReviewView.ALL, files.toUInt())),
            rounds = 0u,
            files = files.toUInt(),
            added = totalAdded,
            removed = totalRemoved,
            drafts = 0u,
            sent = 0u,
            discardDrafts = false,
            startOver = true,
        )
        val page = ReviewPage(
            header = header,
            banners = emptyList(),
            rows = allRows,
            empty = null,
            toFetch = emptyList(),
            opening = false,
        )
        return Workload(page = page, fileRowsByPath = byPath, firstPath = "crates/module_00/src/file_000.rs")
    }

    private class BenchChatSource(private val page: ReviewPage) : ChatSource {
        override fun reviewPage(): ReviewPage = page
        override suspend fun openReview(baseBranch: String?, refresh: Boolean): ReviewOutcome = ReviewOutcome.Done
        override suspend fun reviewFiles(paths: List<String>): ReviewOutcome = ReviewOutcome.Done
        override suspend fun reviewContext(ask: ReviewContextAsk): ReviewOutcome = ReviewOutcome.Done
        override suspend fun editReview(changes: List<ReviewChange>): ReviewOutcome = ReviewOutcome.Done
        override fun chooseInReview(choice: ReviewChoice) {}
        override fun reviewAnchor(from: Int, to: Int): ReviewAnchor? = null
        override fun closeReview() {}
        override fun opening(): ChatDelta = ChatDelta(
            chat = 0uL,
            rows = emptyList(),
            keys = KeysMoved.Reload(emptyList()),
            review = page,
        )
        override fun follow(following: Boolean) {}
        override fun rowsFor(keys: List<String>): List<Row> = emptyList()
        override suspend fun send(draft: Draft): Result<SendOutcome> =
            Result.success(SendOutcome(inputId = ByteKey.of(1), state = InputState.Sent))
        override suspend fun answer(ask: String, choice: Int, note: String?): ActOutcome? = ActOutcome.Done
        override suspend fun answerQuestions(ask: String, responses: List<QuestionResponse>): ActOutcome? = ActOutcome.Done
        override suspend fun replyInstead(ask: String, text: String, soFar: List<QuestionResponse>): ActOutcome? = ActOutcome.Done
        override suspend fun answerForm(ask: String, values: List<FormValue>): ActOutcome? = ActOutcome.Done
        override fun toggleRun(member: String) {}
        override fun toggleGroup(member: String) {}
        override fun toggleTurn(turn: ULong) {}
        override suspend fun withdraw(inputId: ByteKey): ActOutcome? = ActOutcome.Done
        override fun draftOf(inputId: ByteKey): Draft? = null
        override suspend fun sendNow(inputId: ByteKey): ActOutcome? = ActOutcome.Done
        override suspend fun resend(inputId: ByteKey): SendOutcome? = null
        override fun discard(inputId: ByteKey) {}
        override suspend fun interrupt(): ActOutcome? = ActOutcome.Done
        override suspend fun stopJob(key: String): ActOutcome? = ActOutcome.Done
        override suspend fun changeSetting(setting: SettingChange): ActOutcome? = ActOutcome.Done
        override suspend fun resume(draft: Draft): ActOutcome? = ActOutcome.Done
        override suspend fun pageOlder(): PageOutcome? = PageOutcome.Arrived(0u)
        override suspend fun putBlob(data: ByteArray, name: String, mime: String): Result<BlobRef> =
            Result.failure(RuntimeFailure("no blobs"))
        override fun blob(hash: ByteKey): ByteArray? = null
        override suspend fun readFile(link: FileLink): Result<FilePage> =
            Result.failure(RuntimeFailure("no"))
        override suspend fun openOverview(): Result<Overview> =
            Result.failure(RuntimeFailure("no"))
    }
}
