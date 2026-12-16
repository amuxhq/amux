import AmuxAppCore
import AmuxMirror
import AmuxValues
import AmuxWords
import SwiftUI

/// Where the person writes to a chat's agent, as the app's core has it: the
/// messages waiting for the agent's turn to end, what the core has to say,
/// the commands a "/" matches, and the field with its one button.
public struct ChatComposer: View {
    private let chat: ChatMirror
    private let files: PickedFiles
    private let bytes: (BlobRef) -> Data?
    private let act: (Act) -> Void
    private let active: Bool
    @State private var field = DraftFieldHandle()
    @Environment(\.keys) private var keys

    /// - Parameters:
    ///   - files: where the files picked here wait for the core to ask for
    ///     them.
    ///   - bytes: a file's bytes, once they are here.
    public init(
        _ chat: ChatMirror, files: PickedFiles, bytes: @escaping (BlobRef) -> Data?, act: @escaping (Act) -> Void,
        active: Bool = true
    ) {
        self.chat = chat
        self.files = files
        self.bytes = bytes
        self.act = act
        self.active = active
    }

    private var composer: AmuxAppCore.ComposerView { chat.composerStatic }
    private var agent: AgentView { chat.parts.agent }

    public var body: some View {
        VStack(spacing: 8) {
            if let notice = composer.notice {
                HStack(alignment: .firstTextBaseline) {
                    Text(ChatWords.notice(notice, agent: agent.card?.providerName))
                        .foregroundStyle(Palette.failure)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    OfferButton(composer.putAwayNotice, act: press) {
                        Icon(.x, size: 11).foregroundStyle(Palette.textSecondary)
                    }
                    .buttonStyle(.plain)
                    .help("Dismiss")
                    .accessibilityLabel("Dismiss")
                }
                .font(.ui(.meta))
            }
            if let signIn = composer.signIn {
                SignInNotice(signIn: signIn, host: agent.card?.host ?? "")
            }
            let lost = composer.underway.filter { $0.discard.shown }
            if !lost.isEmpty {
                LostList(lost: lost)
            }
            if !composer.queue.isEmpty {
                QueueList(queue: composer.queue.map { ($0.row, press($0.sendNow), press($0.withdraw)) })
            }
            if composer.field != nil {
                writing
            } else if composer.mode == .ended {
                Text(ChatWords.endedForGood(provider: agent.card?.providerName ?? "")).font(.ui(.meta))
                    .foregroundStyle(Palette.textSecondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.vertical, 8)
            }
        }
    }

    private var writing: some View {
        ComposerFrame(field: field) {
            if !composer.commands.isEmpty {
                CommandList(commands: composer.commands.map { ($0.command, $0.lit, press($0.pick) ?? {}) })
            }
            if let comments = composer.comments {
                ChipLabel(
                    icon: .icon(.messageSquareText),
                    text: ChatWords.reviewChip(comments), menu: false
                )
                .padding(.horizontal, 8)
                .padding(.top, 8)
            }
        } words: { focused, dropping in
            let target = KeysTarget.field(.message(chat.id))
            MessageField(
                chat: chat, files: files, bytes: bytes, act: act, placeholder: placeholder, lines: 2...12,
                handle: field, active: active,
                focused: { now in
                    focused(now)
                    guard active else { return }
                    if now { keys?.took(target) } else { keys?.lost(target) }
                },
                dropping: dropping
            )
            // The field takes the keys when the core asks, as any field
            // that names itself to it does.
            .onAppear {
                if active { mountField(target) }
            }
            .onChange(of: active) { _, now in
                if now { mountField(target) } else { keys?.unmount(target) }
            }
            .onChange(of: chat.id) { old, now in
                keys?.unmount(.field(.message(old)))
                if active { mountField(.field(.message(now))) }
            }
            .onDisappear { keys?.unmount(target) }
        } controls: {
            AttachButton(field: field, message: "Attach files for \(agent.name)")
            Spacer(minLength: 8)
            ComposerRunsOn(chat: chat)
        } action: {
            button.background {
                if active {
                    OfferButton(composer.stop, act: press) { Text("Stop") }
                        .keyboardShortcut(".", modifiers: .command)
                        .opacity(0)
                        .frame(width: 0, height: 0)
                        .accessibilityHidden(true)
                }
            }
        }
    }

    @ViewBuilder private var button: some View {
        switch composer.button {
        case .send(let offer):
            RoundButton(face: .send, enabled: offer.ready != nil, help: "Send (↩)") { press(offer)?() }
        case .queue(let offer):
            RoundButton(face: .send, enabled: offer.ready != nil, help: "Queue (↩)") { press(offer)?() }
        case .stop(let offer):
            RoundButton(face: .stop, enabled: offer.ready != nil, help: "Stop (⌘.)") { press(offer)?() }
        }
    }

    private func mountField(_ target: KeysTarget) {
        keys?.mount(target) {
            field.focus()
            return field.view.map { $0.window?.firstResponder === $0 } ?? false
        }
    }

    private func press(_ ready: Act) {
        field.finish()
        act(ready)
    }

    private func press(_ offer: Offer) -> (() -> Void)? {
        offer.ready.map { ready in { press(ready) } }
    }

    /// What the empty field says: what to write, or what sending waits for
    /// while the draft is kept, as the core says.
    private var placeholder: String {
        let working = if case .send = composer.button { false } else { true }
        return ChatWords.placeholder(
            composer.mode, wait: composer.wait, host: agent.card?.host ?? "", working: working, device: .mac)
    }
}

/// Keeps `chat.parts.card` observation off `ChatComposer.body` so streaming
/// card updates don't re-evaluate the whole composer or `MessageField`.
private struct ComposerRunsOn: View {
    let chat: ChatMirror

    var body: some View {
        if let card = chat.parts.card {
            RunsOnChip(card: card, provider: chat.parts.agent.card?.provider ?? "")
        }
    }
}
