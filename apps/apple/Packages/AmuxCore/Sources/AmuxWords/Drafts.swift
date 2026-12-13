import AmuxValues

extension Draft {
    /// Words followed by attachments.
    public init(words: String, attachments: [DraftAttachment]) {
        self.init(parts: (words.isEmpty ? [] : [.text(words)]) + attachments.map(DraftPart.attachment))
    }

    /// Words with each attachment at its place among their characters, in
    /// order, and those placed nowhere after every word.
    public init(words: String, attachments: [DraftAttachment], places: [Int?]) {
        let characters = Array(words)
        var parts: [DraftPart] = []
        var trailing: [DraftAttachment] = []
        var cursor = 0
        for (attachment, place) in zip(attachments, places) {
            guard let place else {
                trailing.append(attachment)
                continue
            }
            let at = min(max(place, cursor), characters.count)
            if at > cursor {
                parts.append(.text(String(characters[cursor..<at])))
                cursor = at
            }
            parts.append(.attachment(attachment))
        }
        if cursor < characters.count { parts.append(.text(String(characters[cursor...]))) }
        self.init(parts: parts + trailing.map(DraftPart.attachment))
    }

    /// Each attachment's place among the words' characters, in order; nil
    /// for a photo or file after every word, so words typed later go before
    /// it. A paste keeps its place wherever it is, so words typed after it
    /// go after it as they did before it was put back.
    public var places: [Int?] {
        let lastWords = parts.lastIndex { if case .text = $0 { true } else { false } }
        var count = 0
        var places: [Int?] = []
        for (index, part) in parts.enumerated() {
            switch part {
            case .text(let words): count += words.count
            case .attachment(let attachment):
                let pasted = if case .text = attachment { true } else { false }
                places.append(pasted || lastWords.map { index < $0 } == true ? count : nil)
            }
        }
        return places
    }

    /// The prompt's text as its host receives it: each attachment's place
    /// marked with U+FFFC.
    public var text: String {
        parts.map { part in
            if case .text(let words) = part { words } else { "\u{FFFC}" }
        }.joined()
    }

    /// The words alone, as a field that shows no attachments holds them.
    public var words: String {
        parts.compactMap { part in
            if case .text(let words) = part { words } else { nil }
        }.joined()
    }

    /// The draft without the spaces and line breaks around all of it.
    public var trimmed: Draft {
        var parts = parts
        while case .text(let words)? = parts.first {
            let left = String(words.drop(while: \.isWhitespace))
            if left.isEmpty { parts.removeFirst() } else { parts[0] = .text(left); break }
        }
        while case .text(let words)? = parts.last {
            let left = String(words.reversed().drop(while: \.isWhitespace).reversed())
            if left.isEmpty { parts.removeLast() } else { parts[parts.count - 1] = .text(left); break }
        }
        return Draft(parts: parts)
    }

    /// Nothing to send: no attachment, and no words but spaces.
    public var isBlank: Bool {
        parts.allSatisfy { part in
            if case .text(let words) = part { words.allSatisfy(\.isWhitespace) } else { false }
        }
    }

    /// The attachments in order, nil when there are none.
    public var attachments: [DraftAttachment]? {
        let attached = parts.compactMap { part in
            if case .attachment(let attachment) = part { attachment } else { nil }
        }
        return attached.isEmpty ? nil : attached
    }
}

extension DraftAttachment {
    /// The file it names, for a picture or a file; a paste and a page's
    /// comments travel in the message itself.
    public var blob: BlobRef? {
        switch self {
        case .image(let blob), .file(let blob): blob
        // A capture is stored on the agent's host already, not held here.
        case .text, .page, .terminal: nil
        }
    }

    /// The attachment as a chip shows it.
    public var view: AttachmentView {
        switch self {
        case .image(let blob): .image(blob)
        case .file(let blob): blob.isVideo ? .video(blob) : .file(blob)
        case .text(let name, let text): .text(name: name, lines: UInt32(Self.lines(text)), text: text)
        case .terminal(let capture):
            .terminal(
                TerminalCard(
                    name: capture.name, command: capture.command, exitCode: capture.exitCode, durationMs: nil,
                    cwd: "", text: capture.text, file: capture.file, tail: []))
        case .page(let page):
            .page(title: page.title.isEmpty ? page.url : page.title,
                  comments: UInt32(page.comments.count),
                  images: page.comments.compactMap(\.image))
        }
    }

    /// Lines as the chat counts them: a last line break ends a line rather
    /// than starting one.
    public static func lines(_ text: String) -> Int {
        var lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        if lines.last?.isEmpty == true { lines.removeLast() }
        return lines.count
    }
}
