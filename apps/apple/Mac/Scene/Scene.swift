import AmuxAppCore
import AmuxMacScreens
import AmuxMirror
import AmuxValues
import AppKit
import Foundation
import SwiftUI

/// One picture of the app's window, as `marketing/scene.py` asks for it.
private struct Shot: Decodable {
    /// The picture's file, before `-dark.png` and `-light.png`.
    var name: String
    /// The agent whose chat is open, by name.
    var agent: String
    var width: Double
    var height: Double
    /// The review open beside the chat.
    var review: Review?

    struct Review: Decodable {
        /// Words in the line the comment is on.
        var line: String
        var comment: String
    }
}

/// The Mac app's window on the amux `AMUX_CONFIG` names, photographed with
/// nothing on the desktop: `--shots` names a file of ``Shot``s and `--out`
/// the folder they go to, each in dark and light.
@main
enum Scene {
    @MainActor
    static func main() {
        func value(_ name: String) -> String? {
            let arguments = CommandLine.arguments
            return arguments.firstIndex(of: name).flatMap { $0 + 1 < arguments.count ? arguments[$0 + 1] : nil }
        }
        guard let out = value("--out"), let list = value("--shots"),
            ProcessInfo.processInfo.environment["AMUX_CONFIG"] != nil
        else {
            print("--out and --shots must be given, and AMUX_CONFIG name the amux to show")
            exit(2)
        }
        NSApplication.shared.setActivationPolicy(.prohibited)
        Task { @MainActor in
            do {
                let shots = try JSONDecoder().decode([Shot].self, from: Data(contentsOf: URL(filePath: list)))
                try await Photographer().take(shots, to: URL(filePath: out))
                exit(0)
            } catch {
                print("FAILED \(error)")
                exit(1)
            }
        }
        RunLoop.main.run()
    }
}

@MainActor
private final class Photographer {
    private struct Failed: Error, CustomStringConvertible {
        let description: String
    }

    private let app = MacApp()
    private let window = OffDisplayWindow()

    func take(_ shots: [Shot], to out: URL) async throws {
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        await app.start()
        guard let desk = app.desk else { throw Failed(description: "not attached: \(app.phase)") }
        let pages = desk.mirror.shared.pages
        // The scene's person set this Mac up long ago.
        try await until("the profile's steps") { pages.setup != nil }
        while let step = pages.setup?.step {
            app.doing.press(step.later)
            try await Task.sleep(for: .milliseconds(100))
        }

        let host = NSHostingController(rootView: DeskWindow(app: app).environment(\.desk, app.doing))
        host.sizingOptions = []
        window.contentViewController = host
        window.appear()
        for shot in shots {
            window.setContentSize(CGSize(width: shot.width, height: shot.height))
            try await open(shot, in: desk.mirror)
            for (name, appearance) in [("dark", NSAppearance.Name.darkAqua), ("light", .aqua)] {
                window.appearance = NSAppearance(named: appearance)
                guard let picture = await window.settled() else {
                    throw Failed(description: "no picture of \(shot.name)")
                }
                try picture.write(to: out.appending(path: "\(shot.name)-\(name).png"))
            }
            print("scene: \(shot.name)")
        }
        window.dismiss()
    }

    private func open(_ shot: Shot, in mirror: DeskMirror) async throws {
        let doing = app.doing
        try await until("\(shot.agent) in the list") { row(shot.agent, in: mirror) != nil }
        if let row = row(shot.agent, in: mirror) { doing.press(row.menu.open) }
        try await until("\(shot.agent)'s chat") { mirror.chat?.rows.isEmpty == false }
        guard let chat = mirror.chat else { return }
        guard let review = shot.review else {
            if mirror.frame.tools?.open == true { doing.send(.tools(chat.id, .toggle)) }
            return
        }
        doing.send(.tools(chat.id, .open(.review)))
        try await until("the line holding \(review.line)") { line(review.line, in: chat) != nil }
        // Another client of the scene may have written it already.
        guard drafts(chat) == 0, let line = line(review.line, in: chat) else { return }
        doing.act(.review(chat.id, .commentOn(line)))
        try await until("the comment being written") { chat.parts.review?.page?.writing != nil }
        guard let writing = chat.parts.review?.page?.writing else { return }
        let words = AmuxAppCore.Words(text: review.comment, files: [])
        doing.act(fieldTyped(field: .reviewComment(chat.id), words: words, rev: writing.field.rev))
        try await until("the comment's words") { chat.parts.review?.page?.writing?.save.ready != nil }
        if let save = chat.parts.review?.page?.writing?.save { doing.press(save) }
        try await until("the comment") { drafts(chat) > 0 }
    }

    private func row(_ name: String, in mirror: DeskMirror) -> AgentRow? {
        mirror.shared.agents.first { $0.row.card.name == name }
    }

    private func drafts(_ chat: ChatMirror) -> UInt32 {
        chat.parts.review?.page?.header?.drafts ?? 0
    }

    /// The key of the review's first line holding these words.
    private func line(_ text: String, in chat: ChatMirror) -> String? {
        chat.review.first {
            if case .line(let line) = $0.of { line.text.contains(text) } else { false }
        }?.key
    }

    private func until(_ what: String, _ check: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(60)
        while !check() {
            guard ContinuousClock.now < deadline else { throw Failed(description: "never saw \(what)") }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}
