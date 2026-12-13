import AmuxCore
import AmuxMacScreens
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

    private let model = AppModel()
    private let window = OffDisplayWindow()

    func take(_ shots: [Shot], to out: URL) async throws {
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        await model.start()
        guard model.phase == .attached else { throw Failed(description: "not attached: \(model.phase)") }
        // The scene's person set this Mac up long ago.
        try await until("the profile's steps") { model.setup?.state != nil }
        while model.setup?.step != nil {
            model.setup?.later()
            try await Task.sleep(for: .milliseconds(100))
        }
        // The list leaves agents at work out until they are asked for.
        model.place.working = true

        let host = NSHostingController(rootView: AppWindow(model: model))
        host.sizingOptions = []
        window.contentViewController = host
        window.appear()
        for shot in shots {
            window.setContentSize(CGSize(width: shot.width, height: shot.height))
            try await open(shot)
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

    private func open(_ shot: Shot) async throws {
        try await until("\(shot.agent) in the list") { agent(shot.agent) != nil }
        model.place.agent = agent(shot.agent)
        try await until("\(shot.agent)'s chat") { model.chat?.model.ids.isEmpty == false }
        guard let review = shot.review else {
            model.place.toolsOpen = false
            return
        }
        model.place.show(.review)
        try await until("the line holding \(review.line)") { line(review.line) != nil }
        guard let page = model.chat?.reviewPage, let row = line(review.line) else { return }
        // Another client of the scene may have written it already.
        guard page.page.header?.drafts == 0 else { return }
        page.select(row)
        page.comment(review.comment)
        try await until("the comment") { (model.chat?.reviewPage?.page.header?.drafts ?? 0) > 0 }
    }

    private func agent(_ name: String) -> AgentKey? {
        model.agents.first { $0.name == name }?.agent
    }

    private func line(_ text: String) -> Int? {
        model.chat?.reviewPage?.page.rows.firstIndex {
            if case .line(let line) = $0.of { line.text.contains(text) } else { false }
        }
    }

    private func until(_ what: String, _ check: () -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(60)
        while !check() {
            guard ContinuousClock.now < deadline else { throw Failed(description: "never saw \(what)") }
            try await Task.sleep(for: .milliseconds(50))
        }
    }
}
