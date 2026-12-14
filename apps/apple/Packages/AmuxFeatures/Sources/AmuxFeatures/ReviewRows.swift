import AmuxCore
import AmuxDesign
import AmuxWords
import SwiftUI

// What stands among and around a review's code, as views: the page and a
// sent review's round show the same ones.

/// A comment where the page placed it: under its lines, under its file's
/// head, or folded when outdated. A draft's bar is the accent, a sent one's
/// muted. One not drawn under its lines shows the code it was written on,
/// as stored with it.
struct ReviewCommentCard: View {
    @Environment(\.design) private var design
    let comment: ReviewCommentRow
    /// The size code is drawn at.
    let size: CGFloat

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Rectangle()
                .fill(comment.state == .draft ? design.accent.color : design.inkMuted.color)
                .frame(width: 3)
            VStack(alignment: .leading, spacing: 6) {
                Text(verbatim: heading)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .lineLimit(comment.folded ? 1 : 2)
                if comment.folded {
                    Text(verbatim: comment.text)
                        .designFont(.body, design)
                        .foregroundStyle(design.inkMuted.color)
                        .lineLimit(1)
                } else {
                    if !comment.snippet.isEmpty {
                        VStack(alignment: .leading, spacing: 0) {
                            if !comment.scope.isEmpty {
                                Text(verbatim: comment.scope.joined(separator: " \u{203A} "))
                                    .designFont(.monoSmall, design)
                                    .foregroundStyle(design.inkFaint.color)
                                    .lineLimit(1)
                                    .truncationMode(.head)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                            }
                            PaintedRows(code: comment.snippet, size: size)
                        }
                        .background(design.ground.color)
                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                    }
                    Text(verbatim: comment.text)
                        .designFont(.body, design)
                        .foregroundStyle(design.ink.color)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .fixedSize(horizontal: false, vertical: true)
                    if comment.changedNear {
                        Label(ChatWords.reviewChangedNear, icon: .circleAlert)
                            .designFont(.caption, design)
                            .foregroundStyle(design.inkMuted.color)
                    }
                }
            }
            .padding(.vertical, 8)
            if comment.folded {
                Icon(.chevronDown, size: 14)
                    .foregroundStyle(design.inkFaint.color)
                    .padding(.top, 10)
            }
        }
        .padding(.leading, design.metrics.gutter)
        .padding(.trailing, 14)
        .background(design.raised.color)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    /// "Draft", "Sent in round 2 · Outdated", "Draft · On the file · Lines
    /// 41–42": its state, and where it sits when not under its lines.
    private var heading: String {
        var parts = [ChatWords.reviewCommentState(comment.state)]
        if let at = ChatWords.reviewCommentAt(comment.at) { parts.append(at) }
        if case .lines(let start, let end) = comment.at, !comment.snippet.isEmpty {
            parts.append(ChatWords.reviewLines(start: start, end: end))
        }
        return parts.joined(separator: " · ")
    }
}

/// What the page says about itself above the files, with what can be done
/// about it when anything: a refresh, or trying a snapshot again.
struct ReviewBannerCard: View {
    @Environment(\.design) private var design
    let banner: ReviewBanner
    var act: (() -> Void)?

    var body: some View {
        let words = ChatWords.reviewBanner(banner)
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 10) {
                Icon(glyph, size: 18)
                    .foregroundStyle(warns ? design.ink.color : design.inkMuted.color)
                    .accessibilityHidden(true)
                Text(verbatim: words)
                    .designFont(.detail, design)
                    .foregroundStyle(design.ink.color)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if let act, let action = ChatWords.reviewBannerAction(banner) {
                Button(action: act) { ActionLabel(action, kind: .outline) }
                    .buttonStyle(.amuxControl)
                    .identified("review.banner.action", label: action)
            }
        }
        .padding(14)
        .background(
            RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                .fill(design.raised.color))
        .identified("review.banner", label: words)
    }

    /// The banners that say the page is behind the code catch the eye.
    private var warns: Bool {
        switch banner {
        case .changedSinceYouStarted, .changedSince, .mergeUnderway, .snapshotFailed: true
        default: false
        }
    }

    private var glyph: AmuxIcon {
        switch banner {
        case .changedSinceYouStarted, .changedSince: .refreshCw
        case .movedDrafts: .cornerDownRight
        case .mergeUnderway, .snapshotFailed: .triangleAlert
        case .unreachable: .offline
        case .notARepository, .roundGone: .info
        }
    }
}

/// A comment being written on the lines picked, or one written before being
/// changed, at the foot of the page over the keyboard: the lines it is about
/// stay in sight.
struct ReviewCommentField: View {
    @Environment(\.design) private var design
    /// "Comment on 3 lines", or "Draft" over one being changed.
    let on: String
    /// Deletes a comment written before; nil while writing a new one.
    var remove: (() -> Void)?
    @Binding var note: String
    let cancel: () -> Void
    let save: () -> Void
    @FocusState private var focused: Bool

    private var blank: Bool { note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let remove {
                HStack {
                    Text(verbatim: on)
                        .designFont(.caption, design)
                        .foregroundStyle(design.inkMuted.color)
                    Spacer()
                    Button(action: remove) {
                        Text("Delete")
                            .designFont(.detail, design)
                            .foregroundStyle(design.removed.color)
                            .frame(minWidth: 44, minHeight: 36)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.amuxControl)
                    .identified("review.delete", label: String(localized: "Delete"))
                }
                .padding(.leading, 16)
                .padding(.trailing, 12)
                .padding(.top, 4)
            }
            HStack(alignment: .bottom, spacing: 4) {
                RoundButton(.x, label: String(localized: "Cancel"), identifier: "review.cancel", action: cancel)
                TextField(remove == nil ? on : String(localized: "Comment"), text: $note, axis: .vertical)
                    .lineLimit(1...6)
                    .designFont(.body, design)
                    .foregroundStyle(design.ink.color)
                    .focused($focused)
                    .padding(.vertical, 12)
                    .identified("review.note", label: on, value: note)
                Button(action: save) {
                    Icon(remove == nil ? .arrowUp : .check, size: 20)
                        .foregroundStyle(blank ? design.inkFaint.color : design.ground.color)
                        .frame(width: 36, height: 36)
                        .background(Circle().fill(blank ? design.sunken.color : design.ink.color))
                        .frame(width: 44, height: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.amuxControl)
                .disabled(blank)
                .accessibilityLabel(remove == nil ? String(localized: "Comment") : String(localized: "Save"))
                .identified(
                    remove == nil ? "review.add" : "review.save",
                    label: remove == nil ? String(localized: "Comment") : String(localized: "Save"), enabled: !blank)
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 2)
        }
        .frosted(RoundedRectangle(cornerRadius: 25, style: .continuous))
        .padding(.horizontal, design.metrics.gutter)
        .onAppear { focused = true }
    }
}
