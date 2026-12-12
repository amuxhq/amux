import Foundation

/// The UIKit views this app is allowed to contain.
///
/// Everything else in this package is SwiftUI and platform-neutral, so a
/// screen is a function of its state and can be captured, replayed and — when
/// there is a Mac app — drawn again without being rewritten. A UIKit view is
/// the exception, and an exception is only worth having where a measurement
/// says SwiftUI cannot do the job: a transcript that scrolls at the display's
/// cadence, a field that lays out attachment tokens inline, a diff that
/// selects a range of lines under a finger.
///
/// A leaf is one file under `Leaves/`, wrapped in one representable, named
/// here, and justified by a written measurement. `apps/apple/Tools/feature-lint.sh`
/// refuses UIKit anywhere else in this package, so the list here is the whole
/// of it and nobody has to go looking.
///
/// A case with no file behind it is a candidate, not a leaf: it is what the
/// measurement is about to be taken for.
public enum RegisteredLeaves: String, CaseIterable, Sendable {
    /// Built, and measured by the phone's performance suite: a SwiftUI
    /// stack of the drawn rows placed every one of them again on every
    /// arrival, about 60 ms a frame under a stream, and a lazy stack could
    /// not hold the reader's place. The leaf is a collection view that lays
    /// out the rows in view, keeps the place itself when rows land above
    /// the reader, and hosts the same SwiftUI rows. `docs/IOS.md` has the
    /// numbers.
    case transcriptList
    /// Built on an argument rather than a measurement: a draft's attachments
    /// stand among its words where they were put, and SwiftUI's editor takes
    /// nothing but text, tells nobody where its caret is when a picture is
    /// picked, and gives no way to make a chip one undo step. The leaf is a
    /// text view whose chips are text attachments, which grows to eight lines
    /// and keeps its caret in view as it does.
    case tokenTextField
    /// Drawn inside the two leaves around it, the transcript's cells and the
    /// composer's field: an attachment standing in a line of words is a text
    /// attachment, which only UIKit's text system lays out. Not a view of its
    /// own, so nothing to measure apart from where it is drawn.
    case attachmentChips
    /// Built, and measured by driving the review page in the simulator:
    /// SwiftUI's hold handed over to a drag selected lines, but on the
    /// list's content it kept every swipe that began on a line from
    /// scrolling the page, attached as the content's gesture or beside the
    /// scroll view's. The leaf is UIKit's long press, which fails when the
    /// finger moves first and follows it once held; the lines still report
    /// their own frames and the finger's place is looked up among them.
    /// `docs/IOS.md` has the detail.
    case diffSelection
    /// Built, and measured by the live accessibility audit rather than a
    /// frame time: SwiftUI's `Menu` presents through a UIKit button that
    /// reaches VoiceOver without the menu's name or identifier. The leaf owns
    /// that button so it carries both. `docs/IOS.md` has the detail.
    case menuButton
    /// Built, and measured by the phone's performance suite: the chat's
    /// activity line and the working marks, animated by SwiftUI, held an
    /// iPhone 14 Pro's main thread about 16% busy with nothing arriving
    /// (31% before they stopped re-laying out the composer), and froze
    /// whenever that thread was busy, as when a chat opens. The leaf runs the
    /// same curves as layer animations in the render server.
    /// `docs/IOS.md` has the numbers.
    case workingMotion
    /// Built, and measured by `bench-phone` and `ios perf`: hosting every
    /// transcript row in SwiftUI `UIHostingConfiguration` re-laid out the
    /// growing streaming paragraph via SwiftUI + CoreText on every token
    /// (~18% main-thread busy and 14-18 ms cold/warm opens). Native UIKit
    /// cells drawing pre-built `NSAttributedString` from `AmuxWords` cut
    /// streaming busy ~46% and cold/warm open latency ~60-66%.
    case nativeTranscriptCells
    /// Built, and checked by driving the chat in the simulator: SwiftUI has
    /// no screen-edge gesture, and a drag attached over the chat contends
    /// with every scroll and selection that starts near the edge. The leaf
    /// is UIKit's screen-edge pan, the recognizer the back swipe uses, which
    /// claims a touch only at the edge: the right edge brings the agent's
    /// page in and the left edge takes it away while the feed still scrolls.
    case edgeSwipe
    /// Built on an argument rather than a measurement: a file of megabytes
    /// has to open at a line far down it, with words that can be selected
    /// and searched across lines. SwiftUI selects text only within one
    /// `Text`, and a lazy stack of them has to guess the height of every
    /// wrapped line above the one it opens on. The leaf is one text view
    /// that lays out what it shows and draws its own line numbers.
    case fileLines
    /// Built on an argument rather than a measurement: an opened attachment
    /// covers the screen and is pulled down to go, as a photo viewer's is.
    /// The system's preview cannot be pulled: it draws the file in another
    /// process, which keeps every drag on the file from the app, and its own
    /// swipe down never fires for a picture. The leaf draws a picture itself,
    /// zoomable, under a bar of name, share and close, and keeps the system's
    /// preview for any other file, under the same bar, which takes the pull.
    case attachmentPreview
    /// Built on an argument rather than a measurement: a terminal takes every
    /// key as it is typed, tells a tap from a hold, a scroll and a pinch on
    /// one grid of cells, and draws a screen that changes many times a
    /// second. SwiftUI takes text only through a text field.
    case terminalGridView
    /// Built, and measured by `AmuxFeaturesTests.ReviewPerfTests` on a 120-file,
    /// 18,635-row diff in the iOS Simulator: SwiftUI `ScrollView` + `LazyVStack`
    /// + per-line `GeometryReader` preferences dropped 40/40 frames on smooth
    /// scroll (1,443 ms total work, 6 hitches), froze 562 ms median (930 ms max)
    /// on large jumps, and stalled 114 ms (533 ms max) on file folds. The leaf
    /// is a virtualized `UIScrollView` with an O(log F) per-file layout index
    /// and a viewport-sized 8-bit CoreText canvas, cutting smooth scroll to
    /// 1/40 frames over 16.7 ms (248 ms total, 0 hitches), large jumps to
    /// 8.4 ms (66.9x faster), and file folds to 7.7 ms (14.8x faster).
    case reviewScrollView
}
