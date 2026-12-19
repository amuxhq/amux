import UIKit

/// The app's visual language, as values.
///
/// One rule outranks the rest: colour means attention. An agent with nothing
/// to say is drawn achromatically, so the eye lands on the one that does
/// without anyone hunting for a badge — which is why there is a single
/// chromatic accent and every other token is a neutral grey.
public struct Design: Sendable, Equatable {
    public let name: String

    // Ground and surfaces: plain neutral greys with no tint, so the one
    // colour on the screen is the accent.
    public let ground: Ramp
    public let raised: Ramp
    public let sunken: Ramp
    public let hairline: Ramp

    // Ink. Neither pole is absolute: pure black on white is heavy and pure
    // white on black glares, so both back off a step from their ground.
    public let ink: Ramp
    public let inkMuted: Ramp
    public let inkFaint: Ramp

    /// The one chromatic voice, spent only on something that is waiting.
    public let accent: Ramp
    public let onAccent: Ramp

    /// What a change added and what it took away.
    public let added: Ramp
    public let removed: Ramp

    /// Code's colours, by kind of token.
    public let syntax: Syntax

    public let faces: Faces
    public let metrics: Metrics
    public let type: Typography
    public let surfaces: Surfaces

    public init(
        name: String, ground: Ramp, raised: Ramp, sunken: Ramp, hairline: Ramp, ink: Ramp,
        inkMuted: Ramp, inkFaint: Ramp, accent: Ramp, onAccent: Ramp, added: Ramp,
        removed: Ramp, syntax: Syntax, faces: Faces, metrics: Metrics, type: Typography,
        surfaces: Surfaces
    ) {
        self.name = name
        self.ground = ground
        self.raised = raised
        self.sunken = sunken
        self.hairline = hairline
        self.ink = ink
        self.inkMuted = inkMuted
        self.inkFaint = inkFaint
        self.accent = accent
        self.onAccent = onAccent
        self.added = added
        self.removed = removed
        self.syntax = syntax
        self.faces = faces
        self.metrics = metrics
        self.type = type
        self.surfaces = surfaces
    }

    /// The colours code is drawn in, the second exception to the neutral ramp.
    public struct Syntax: Sendable, Equatable {
        public let keyword: Ramp
        public let string: Ramp
        public let number: Ramp
        public let type: Ramp
        public let function: Ramp
        public let comment: Ramp
        public let property: Ramp
        public let `operator`: Ramp
        public let punctuation: Ramp

        public init(
            keyword: Ramp, string: Ramp, number: Ramp, type: Ramp, function: Ramp, comment: Ramp,
            property: Ramp, operator: Ramp, punctuation: Ramp
        ) {
            self.keyword = keyword
            self.string = string
            self.number = number
            self.type = type
            self.function = function
            self.comment = comment
            self.property = property
            self.operator = `operator`
            self.punctuation = punctuation
        }
    }

    public struct Metrics: Sendable, Equatable {
        public let cardRadius: CGFloat
        public let controlRadius: CGFloat
        /// The radius of anything that floats free of an edge; a detached
        /// surface is rounder than one that meets a border.
        public let floatRadius: CGFloat
        public let rowPadding: CGFloat
        public let gutter: CGFloat
        public let feedGap: CGFloat
        public let hairline: CGFloat

        public init(
            cardRadius: CGFloat, controlRadius: CGFloat, floatRadius: CGFloat,
            rowPadding: CGFloat, gutter: CGFloat,
            feedGap: CGFloat, hairline: CGFloat
        ) {
            self.cardRadius = cardRadius
            self.controlRadius = controlRadius
            self.floatRadius = floatRadius
            self.rowPadding = rowPadding
            self.gutter = gutter
            self.feedGap = feedGap
            self.hairline = hairline
        }
    }

    /// How a raised thing separates itself from what is behind it.
    public enum Separation: String, Sendable {
        /// A rule between rows, and no container at all.
        case rule
        /// A filled surface with a hairline border.
        case card
        /// Glass, and nothing else — no border, no shadow.
        case glass
    }

    public struct Surfaces: Sendable, Equatable {
        public let separation: Separation
        /// Whether the ground is flat or graduated.
        public let graduated: Bool
    }

    /// Where a surface may be glass.
    public enum Prominence: Sendable { case subject, plain }

    public struct Typography: Sendable, Equatable {
        /// Agent and host names in the mono face.
        public let identifierIsMono: Bool
        public let titleWeight: UIFont.Weight
        /// How big a screen's own name is.
        public let titleSize: CGFloat
        public let bodySize: CGFloat
        public let tightTracking: CGFloat

        public init(
            identifierIsMono: Bool, titleWeight: UIFont.Weight, titleSize: CGFloat,
            bodySize: CGFloat, tightTracking: CGFloat
        ) {
            self.identifierIsMono = identifierIsMono
            self.titleWeight = titleWeight
            self.titleSize = titleSize
            self.bodySize = bodySize
            self.tightTracking = tightTracking
        }
    }

    /// The app's one skin: type-led, rules instead of containers, and mono
    /// kept for code: commands, paths and diffs.
    public static let app = Design(
        name: "Studio",
        ground: Ramp(0xFFFFFF, 0x000000),
        raised: Ramp(0xFFFFFF, 0x1C1C1E),
        sunken: Ramp(0xF2F2F4, 0x161618),
        hairline: Ramp(0xDCDCE0, 0x38383A),
        ink: Ramp(0x1D1C1F, 0xF5F5F7),
        inkMuted: Ramp(0x5E5E66, 0x98989F),
        inkFaint: Ramp(0x8A8A93, 0x6E6E73),
        accent: Ramp(0x0071C2, 0x3B90DF),
        onAccent: Ramp(0xFFFFFF, 0xFFFFFF),
        added: Ramp(0x087F51, 0x3DBE7E),
        removed: Ramp(0xCB3544, 0xE05561),
        syntax: Syntax(
            keyword: Ramp(0xA626A4, 0xC678DD),
            string: Ramp(0x1F7220, 0x98C379),
            number: Ramp(0xAE3F00, 0xD8905A),
            type: Ramp(0x885A01, 0xE5C07B),
            function: Ramp(0x2859D7, 0x61AFEF),
            comment: Ramp(0x62626A, 0x898E98),
            property: Ramp(0xBB233E, 0xE06C75),
            operator: Ramp(0x006A87, 0x56B6C2),
            punctuation: Ramp(0x5E5E66, 0xABB2BF)),
        faces: .geist,
        metrics: Metrics(
            cardRadius: 16, controlRadius: 12, floatRadius: 26,
            rowPadding: 12, gutter: 16, feedGap: 16,
            hairline: 0.5),
        type: Typography(
            identifierIsMono: false, titleWeight: .semibold,
            titleSize: 26, bodySize: 16, tightTracking: -0.4),
        surfaces: Surfaces(separation: .rule, graduated: false))

    /// Every colour token in the order a catalogue or a pinned table reads
    /// them, so no token can be added without showing up in both.
    public var colours: [(name: String, ramp: Ramp)] {
        [
            ("ground", ground), ("raised", raised), ("sunken", sunken),
            ("hairline", hairline), ("ink", ink), ("inkMuted", inkMuted),
            ("inkFaint", inkFaint), ("accent", accent), ("onAccent", onAccent),
            ("added", added), ("removed", removed),
            ("keyword", syntax.keyword), ("string", syntax.string), ("number", syntax.number),
            ("type", syntax.type), ("function", syntax.function), ("comment", syntax.comment),
            ("property", syntax.property), ("operator", syntax.operator), ("punctuation", syntax.punctuation),
        ]
    }
}
