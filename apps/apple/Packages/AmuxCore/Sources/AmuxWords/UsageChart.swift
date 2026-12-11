import AmuxValues
import Foundation

/// The Usage page's chart of tokens laid out for any size: what each bar's
/// parts come to against the axis, and what the axis and the bars say. A
/// renderer only scales it.
public struct UsageChart: Equatable, Sendable {
    public struct Part: Equatable, Sendable, Identifiable {
        public var provider: String
        public var name: String
        /// sRGB `0xRRGGBB`.
        public var colour: UInt32
        /// How much of the axis it takes, 0...1.
        public var share: Double
        /// Its tokens, as the hovered bar lists them.
        public var tokens: String
        public var id: String { provider }
    }

    public struct Bar: Equatable, Sendable, Identifiable {
        public var startsAt: Date
        /// Bottom first.
        public var parts: [Part]
        /// Under the bar; nil where there is no room for every bar's.
        public var label: String?
        /// The whole of it, for the hover and for someone who cannot see it.
        public var title: String
        public var tokens: String
        public var id: Date { startsAt }
    }

    public struct Tick: Equatable, Sendable, Identifiable {
        public var share: Double
        public var label: String
        public var id: Double { share }
    }

    public var bars: [Bar]
    public var ticks: [Tick]
    /// Each provider in it, in the order their parts are stacked, with its
    /// tokens over the whole range.
    public var legend: [Part]

    public init(_ activity: ActivitySummary, range: ActivityRange) {
        let totals = activity.bars.map { $0.parts.reduce(0) { $0 + $1.used.tokens } }
        let tallest = Double(totals.max() ?? 0)
        let step = Self.step(upTo: tallest)
        let count = tallest > 0 ? Int((tallest / step - 1e-9).rounded(.up)) : 0
        let top = step * Double(max(count, 1))
        ticks = (0...count).map { at in
            Tick(share: step * Double(at) / top, label: UsageWords.short(step * Double(at)))
        }
        let part = { (part: ProviderPart) in
            Part(
                provider: part.provider, name: part.providerName, colour: part.colour,
                share: Double(part.used.tokens) / top, tokens: UsageWords.tokens(part.used.tokens))
        }
        bars = zip(activity.bars, totals).enumerated().map { index, bar in
            let starts = Date(milliseconds: bar.0.startsAtMs)
            return Bar(
                startsAt: starts, parts: bar.0.parts.filter { $0.used.tokens > 0 }.map(part),
                label: Self.label(starts, range: range, index: index, count: activity.bars.count),
                title: Self.title(starts, range: range), tokens: UsageWords.tokens(bar.1))
        }
        legend = activity.providers.filter { $0.used.tokens > 0 }.map(part)
    }

    /// A round step that puts the tallest bar about four steps up.
    static func step(upTo tallest: Double) -> Double {
        guard tallest > 0 else { return 1 }
        let rough = tallest / 4
        let magnitude = pow(10, floor(log10(rough)))
        return magnitude * ([1.0, 2, 2.5, 5].first { $0 * magnitude >= rough } ?? 10)
    }

    private static func label(_ at: Date, range: ActivityRange, index: Int, count: Int) -> String? {
        switch range {
        case .today: index % 6 == 0 ? at.formatted(date: .omitted, time: .shortened) : nil
        case .week: at.formatted(.dateTime.weekday(.abbreviated).day())
        // Counted back from today, so the last bar always has its date.
        case .month: (count - 1 - index) % 7 == 0 ? at.formatted(.dateTime.day().month(.abbreviated)) : nil
        }
    }

    private static func title(_ at: Date, range: ActivityRange) -> String {
        switch range {
        case .today: at.formatted(date: .omitted, time: .shortened)
        case .week, .month: at.formatted(.dateTime.weekday(.abbreviated).day().month(.abbreviated))
        }
    }
}
