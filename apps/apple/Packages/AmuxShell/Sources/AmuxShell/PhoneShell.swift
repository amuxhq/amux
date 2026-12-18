import AmuxAppCore
import AmuxDesign
import AmuxFeatures
import AmuxMirror
import AmuxValues
import AmuxWords
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers
import UIKit

/// The iPhone app's shell, driven solely by `PhoneMirror` from `app-phone`:
/// two tabs (`Agents`, `Devices`) under a UIKit `CoreStack`, sheets for
/// New Agent / Settings / Accounts / Pairing, and global alerts/overlays.
public struct PhoneShell: View {
    @Environment(\.design) private var design
    @Environment(\.colorScheme) private var scheme
    @Environment(\.phone) private var phone
    private let mirror: PhoneMirror

    public init(mirror: PhoneMirror) {
        Design.app.dressNavigationBars()
        self.mirror = mirror
    }

    private var frame: Parts<PhoneFrame> { mirror.frame }
    private var pages: Parts<Pages> { mirror.shared.pages }

    public var body: some View {
        let tab = frame.tab
        let pathBinding = Binding<[StackPage]>(
            get: { frame.stack },
            set: { next in
                let current = frame.stack
                if next.count < current.count {
                    for dropped in current.dropFirst(next.count).reversed() {
                        phone.send(.leave(dropped.id))
                    }
                }
            }
        )

        let shellValue: String = if let sheet = frame.sheet {
            switch sheet.kind {
            case .settings, .accounts: "you"
            case .newAgent: tab == .agents ? "agents" : "hosts"
            }
        } else {
            tab == .agents ? "agents" : "hosts"
        }
        let topHasSheet = frame.sheet != nil || pages.devices?.pairing != nil
        mainContent(pathBinding: pathBinding, tab: tab)
            .agentQuestion(pages.agents)
            .signInQuestions(
                pages.account?.end,
                shown: !topHasSheet && frame.gone == nil && pages.crashes == nil
            )
            .modifier(PhoneSheets(mirror: mirror, sheetView: sheetView))
            .modifier(PhoneAlerts(mirror: mirror))
            .onChange(of: openPageIds) { _, listed in
                PhonePageWebs.shared.keep(listed)
            }
            .accessibilityElement(children: .contain)
            .identified("shell", value: shellValue)
    }

    private func mainContent(pathBinding: Binding<[StackPage]>, tab: AmuxAppCore.Tab) -> some View {
        ZStack {
            CoreStack(
                place: tab,
                title: Self.tabTitle(tab),
                path: pathBinding,
                root: PhoneTabs(mirror: mirror)
            ) { item in
                PhoneStackPage(mirror: mirror, item: item)
            }
            .ignoresSafeArea()
            .surface()

            if let notMade = frame.notMade {
                VStack {
                    Spacer()
                    notMadeBanner(notMade)
                        .padding(Space.m)
                }
            }

            if let question = pages.accounts?.question {
                DeleteAccountOverlay(question: question)
            }

            if let report = pages.report {
                ReportScreen(report: report)
            }
        }
    }

    private var openPageIds: Set<PhonePageWebs.PageId> {
        var result: Set<PhonePageWebs.PageId> = []
        for (chatId, chat) in mirror.shared.chats {
            for page in chat.parts.previews?.pages ?? [] {
                result.insert(PhonePageWebs.PageId(chat: chatId, page: page.id))
            }
        }
        return result
    }

    fileprivate static func tabTitle(_ tab: AmuxAppCore.Tab) -> String {
        switch tab {
        case .agents: String(localized: "Agents")
        case .devices: String(localized: "Devices")
        }
    }

    // MARK: - Sheets

    @ViewBuilder
    private func sheetView(_ sheet: SheetView) -> some View {
        let dismiss: @MainActor () -> Void = { phone.press(sheet.putAway) }
        switch sheet.kind {
        case .newAgent:
            if let page = pages.newAgent {
                NewAgent(page: page, close: dismiss)
            } else {
                PagePlaceholder(.waiting(String(localized: "Starting agent")), identifier: "new-agent")
            }
        case .settings, .accounts:
            if let accounts = pages.accounts {
                YouScreen(
                    accounts: accounts,
                    offers: frame.offers,
                    account: pages.account,
                    settings: pages.settings,
                    appearance: pages.appearance,
                    notifications: pages.notifications,
                    export: pages.export,
                    close: dismiss
                )
            } else {
                PagePlaceholder(.waiting(String(localized: "Loading settings")), identifier: "settings")
            }
        }
    }

    // MARK: - Banners & alerts

    private func notMadeBanner(_ notMade: NotMade) -> some View {
        let reason = notMadeReason(notMade.why)
        return HStack(spacing: Space.s) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Couldn’t start agent")
                    .designFont(.bodyEmphasis, design)
                    .foregroundStyle(design.ink.color)
                Text(verbatim: reason)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkMuted.color)
                    .lineLimit(2)
            }
            Spacer(minLength: Space.s)
            if frame.offers.newAgent.intent != nil {
                Button("Open") { phone.press(frame.offers.newAgent) }
                    .designFont(.caption, design)
            }
        }
        .padding(Space.m)
        .frosted(RoundedRectangle(cornerRadius: design.metrics.floatRadius, style: .continuous))
        .identified("not-made", value: reason)
    }

    private func notMadeReason(_ why: WhyNot) -> String {
        switch why {
        case .refused(let words): words
        case .outOfReach(let words): words ?? String(localized: "The device couldn’t be reached.")
        case .lost: String(localized: "The connection broke before the device answered.")
        case .notKnown: String(localized: "The connection broke, so the agent may have started.")
        }
    }
}

private struct PhoneSheets<SheetContent: View>: ViewModifier {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let mirror: PhoneMirror
    let sheetView: (SheetView) -> SheetContent

    func body(content: Content) -> some View {
        let frame = mirror.frame
        let pages = mirror.shared.pages
        content
            .sheet(
                item: Binding<SheetItem?>(
                    get: { frame.sheet.map(SheetItem.init) },
                    set: { now in
                        if now == nil, let sheet = frame.sheet {
                            phone.press(sheet.putAway)
                        }
                    }
                )
            ) { item in
                NavigationStack {
                    sheetView(item.sheet)
                }
                .tint(design.accentColor)
                .surface()
                .signInQuestions(
                    pages.account?.end,
                    shown: frame.sheet != nil && frame.gone == nil && pages.crashes == nil
                )
            }
            .sheet(
                isPresented: Binding(
                    get: { pages.devices?.pairing != nil && frame.sheet == nil },
                    set: { now in
                        if !now, let pairing = pages.devices?.pairing {
                            phone.press(pairing.putAway)
                        }
                    }
                )
            ) {
                if let pairing = pages.devices?.pairing {
                    NavigationStack {
                        PairScreen(pairing: pairing) {
                            phone.press(pairing.putAway)
                        }
                    }
                    .tint(design.accentColor)
                    .surface()
                    .signInQuestions(
                        pages.account?.end,
                        shown: frame.sheet == nil && pages.devices?.pairing != nil
                            && frame.gone == nil && pages.crashes == nil
                    )
                }
            }
            .sheet(
                isPresented: Binding(
                    get: {
                        frame.offer && pages.account?.offer != nil
                            && frame.sheet == nil && pages.devices?.pairing == nil
                    },
                    set: { _ in }
                )
            ) {
                if let offer = pages.account?.offer {
                    NavigationStack {
                        SignInOfferPanel(offer: offer)
                    }
                    .presentationDetents([.medium])
                    .tint(design.accentColor)
                    .surface()
                    .interactiveDismissDisabled()
                }
            }
    }
}

private struct PhoneAlerts: ViewModifier {
    @Environment(\.phone) private var phone
    let mirror: PhoneMirror

    func body(content: Content) -> some View {
        let frame = mirror.frame
        let pages = mirror.shared.pages
        let gone = frame.gone
        let crashes = pages.crashes
        content
            .alert(
                goneTitle(gone),
                isPresented: Binding(
                    get: { gone != nil },
                    set: { if !$0, let gone { phone.press(gone.putAway) } }
                ),
                presenting: gone
            ) { gone in
                Button("OK") { phone.press(gone.putAway) }
            } message: { gone in
                Text(goneMessage(gone))
            }
            .alert(
                String(localized: "amux quit unexpectedly"),
                isPresented: Binding(
                    get: { crashes != nil && gone == nil },
                    set: { if !$0, let crashes { dismiss(crashes) } }
                ),
                presenting: crashes
            ) { crashes in
                switch crashes {
                case .maySend(_, let send, let alwaysSend, let dontSend):
                    Button("Send") { phone.press(send) }
                    Button("Always Send") { phone.press(alwaysSend) }
                    Button("Don’t Send", role: .cancel) { phone.press(dontSend) }
                case .notSent(_, let tryAgain, let dontSend):
                    Button("Try Again") { phone.press(tryAgain) }
                    Button("Don’t Send", role: .cancel) { phone.press(dontSend) }
                }
            } message: { crashes in
                switch crashes {
                case .maySend:
                    Text("Send a report so it can be fixed? It says where amux stopped, never your chats, code, or file names.")
                case .notSent:
                    Text("The crash report couldn’t be sent.")
                }
            }
    }

    private func dismiss(_ crashes: CrashesView) {
        switch crashes {
        case .maySend(_, _, _, let dontSend): phone.press(dontSend)
        case .notSent(_, _, let dontSend): phone.press(dontSend)
        }
    }

    private func goneTitle(_ gone: GoneAgent?) -> String {
        guard let gone else { return "" }
        if let name = gone.name, !name.isEmpty { return name }
        return String(localized: "Agent unavailable")
    }

    private func goneMessage(_ gone: GoneAgent) -> String {
        switch gone.why {
        case .deleted: String(localized: "This agent was deleted.")
        case .unlinked: String(localized: "This device is no longer linked.")
        }
    }
}

private struct SheetItem: Identifiable {
    let sheet: SheetView
    var id: UInt64 { sheet.id }
}

/// Hosts `ChatScreen` with iOS photo & file pickers wired into `phone.picked`.
private struct CoreChatHost: View {
    @Environment(\.phone) private var phone
    let mirror: PhoneMirror
    let id: ChatId
    let back: @MainActor () -> Void

    @State private var pickingPhotos = false
    @State private var pickingFiles = false
    @State private var photoItem: PhotosPickerItem?
    @State private var photoCount = 0

    var body: some View {
        Group {
            if let chat = mirror.chat(id) {
                ChatScreen(
                    chat: chat,
                    id: id,
                    back: back,
                    onPickPhotos: { pickingPhotos = true },
                    onPickFiles: { pickingFiles = true }
                )
            } else {
                PagePlaceholder(.waiting(String(localized: "Opening this chat")), identifier: "chat")
            }
        }
        .photosPicker(isPresented: $pickingPhotos, selection: $photoItem, matching: .images)
        .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item]) { result in
            guard case .success(let url) = result else { return }
            let picked = phone.picked.file(url)
            phone.act(.composer(id, .write(.attach(files: [picked], at: nil))))
        }
        .onChange(of: photoItem) { _, item in
            guard let item else { return }
            photoItem = nil
            Task {
                guard let data = try? await item.loadTransferable(type: Data.self) else { return }
                photoCount += 1
                let converted = PickedAttachment.photo(data, types: item.supportedContentTypes, index: photoCount)
                let picked = phone.picked.bytes(converted.data, name: converted.name, mime: converted.mime)
                phone.act(.composer(id, .write(.attach(files: [picked], at: nil))))
            }
        }
    }
}

/// Isolated `Equatable` root view for `CoreStack` so pushing or popping pages
/// on `frame.stack` does not reassign `root.rootView` or re-diff `AgentsHome`.
private struct PhoneTabs: View, Equatable {
    @Environment(\.design) private var design
    @Environment(\.colorScheme) private var scheme
    @Environment(\.phone) private var phone
    let mirror: PhoneMirror

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.mirror === rhs.mirror
    }

    private var frame: Parts<PhoneFrame> { mirror.frame }
    private var pages: Parts<Pages> { mirror.shared.pages }

    var body: some View {
        let selection = Binding<AmuxAppCore.Tab>(
            get: { frame.tab },
            set: { next in
                if let tab = frame.tabs.first(where: { $0.tab == next }) {
                    phone.press(tab.select)
                } else {
                    phone.send(.tab(next))
                }
            }
        )
        let agentsNeedYou = (pages.fleet?.needYou ?? 0) > 0
        let devicesNew = pages.devicesAround.new

        TabView(selection: selection) {
            SwiftUI.Tab(value: AmuxAppCore.Tab.agents) {
                NavigationStack {
                    AgentsHome(mirror: mirror, scope: .fleet)
                }
                .tint(design.accentColor)
            } label: {
                tabLabel(.agents, dot: agentsNeedYou)
            }
            .accessibilityValue(agentsNeedYou ? Text("Needs you") : Text(verbatim: ""))

            SwiftUI.Tab(value: AmuxAppCore.Tab.devices) {
                NavigationStack {
                    HostsTab(mirror: mirror)
                        .navigationDestination(
                            item: Binding<ByteKey?>(
                                get: { pages.devices?.open },
                                set: { next in
                                    if next == nil, let devices = pages.devices {
                                        phone.press(devices.addDevice)
                                    }
                                }
                            )
                        ) { host in
                            HostPage(mirror: mirror, host: host) {
                                if let devices = pages.devices {
                                    phone.press(devices.addDevice)
                                }
                            }
                        }
                }
                .tint(design.accentColor)
            } label: {
                tabLabel(.devices, dot: devicesNew)
            }
            .accessibilityValue(devicesNew ? Text("New") : Text(verbatim: ""))
        }
        .overlay {
            if frame.tab == .agents, frame.offers.newAgent.intent != nil, hasPairedDevice {
                NewAgentButton { phone.press(frame.offers.newAgent) }
            }
        }
        .tint(design.ink.color)
        .page()
    }

    private var hasPairedDevice: Bool {
        switch pages.fleet?.nothing {
        case .none(let paired)?: paired
        case .unknown?: false
        case .noneFound?, nil: pages.fleet != nil
        }
    }

    private func tabIcon(_ tab: AmuxAppCore.Tab) -> AmuxIcon {
        switch tab {
        case .agents: .home
        case .devices: .devices
        }
    }

    private func tabLabel(_ tab: AmuxAppCore.Tab, dot: Bool) -> some View {
        let solid = frame.tab == tab
        let icon = tabIcon(tab)
        return Label {
            Text(PhoneShell.tabTitle(tab))
        } icon: {
            if dot { dotted(icon, solid: solid) } else { icon.image(size: 26, solid: solid) }
        }
    }

    private func dotted(_ icon: AmuxIcon, solid: Bool) -> Image {
        let drawn = icon.image(size: 26, solid: solid)
            .foregroundStyle(design.ink.color)
            .padding(.horizontal, 5)
            .overlay(alignment: .topTrailing) { NeedsYouDot() }
            .environment(\.design, design)
            .environment(\.colorScheme, scheme)
        let renderer = ImageRenderer(content: drawn)
        renderer.scale = AmuxIcon.pixelsPerPoint
        return Image(uiImage: (renderer.uiImage ?? UIImage()).withRenderingMode(.alwaysOriginal))
    }
}

/// Isolated `Equatable` stack page host for `CoreStack` so pages beneath a new
/// push are not reassigned `hosting.rootView` when the stack changes.
private struct PhoneStackPage: View, Equatable {
    @Environment(\.design) private var design
    @Environment(\.phone) private var phone
    let mirror: PhoneMirror
    let item: StackPage

    nonisolated static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.mirror === rhs.mirror && lhs.item == rhs.item
    }

    private var frame: Parts<PhoneFrame> { mirror.frame }
    private var pages: Parts<Pages> { mirror.shared.pages }

    var body: some View {
        content
            .tint(design.accentColor)
            .page()
    }

    @ViewBuilder private var content: some View {
        let leave: @MainActor () -> Void = { phone.send(.leave(item.id)) }
        switch item.page {
        case .chat(let chatId), .message(let chatId):
            CoreChatHost(mirror: mirror, id: chatId, back: leave)
        case .tool(let chatId, let tool):
            toolPage(chatId: chatId, tool: tool, back: leave)
        case .deviceFiles(let of, let tool):
            deviceFilesPage(of: of, tool: tool, back: leave)
        case .settled:
            AgentsHome(mirror: mirror, scope: .closed)
        case .usage:
            if let usage = pages.usage {
                CoreUsagePage(usagePage: usage)
            } else {
                PagePlaceholder(.waiting(String(localized: "Reading usage")), identifier: "usage")
            }
        case .pro:
            if let pro = pages.pro {
                Paywall(pro: pro, close: leave)
            } else {
                PagePlaceholder(.waiting(String(localized: "Loading Pro")), identifier: "paywall")
            }
        case .newAgent:
            if let page = pages.newAgent {
                NewAgent(page: page, close: leave)
            } else {
                PagePlaceholder(.waiting(String(localized: "Starting agent")), identifier: "new-agent")
            }
        case .settings:
            if let accounts = pages.accounts {
                YouScreen(
                    accounts: accounts,
                    offers: frame.offers,
                    account: pages.account,
                    settings: pages.settings,
                    appearance: pages.appearance,
                    notifications: pages.notifications,
                    export: pages.export,
                    close: leave
                )
            } else {
                PagePlaceholder(.waiting(String(localized: "Loading settings")), identifier: "settings")
            }
        }
    }

    @ViewBuilder
    private func toolPage(chatId: ChatId, tool: Tool, back: @escaping @MainActor () -> Void) -> some View {
        let chat = mirror.chat(chatId)
        let device = chat?.parts.agent.card?.host ?? ""
        let branch = chat?.parts.agent.card?.branch
        switch tool {
        case .card:
            CoreChatHost(mirror: mirror, id: chatId, back: back)
        case .review:
            if let chat {
                ReviewScreen(chat: chat, id: chatId, back: back)
            } else {
                PagePlaceholder(.waiting(String(localized: "Reading changes")), identifier: "review")
            }
        case .files:
            CoreFolderPage(
                files: mirror.shared.files[.agent(chatId)],
                of: .agent(chatId),
                asked: "",
                subject: FilesSubject(device: device, agent: true, branch: branch)
            )
        case .folder(let path):
            CoreFolderPage(
                files: mirror.shared.files[.agent(chatId)],
                of: .agent(chatId),
                asked: path,
                subject: FilesSubject(device: device, agent: true, branch: branch)
            )
        case .file(let fileId):
            CoreFilePage(
                files: mirror.shared.files[.agent(chatId)],
                of: .agent(chatId),
                fileId: fileId,
                subject: FilesSubject(device: device, agent: true, branch: branch)
            )
        case .terminal(let viewId):
            if let chat {
                CoreTerminalPage(chat: chat, id: chatId, viewId: viewId, toChat: back)
            } else {
                PagePlaceholder(.waiting(String(localized: "Opening terminal")), identifier: "terminal")
            }
        case .page(let pageId):
            if let chat {
                CorePageView(chat: chat, id: chatId, pageId: pageId)
            } else {
                PagePlaceholder(.waiting(String(localized: "Opening page")), identifier: "browser")
            }
        }
    }

    @ViewBuilder
    private func deviceFilesPage(of: FilesOf, tool: Tool, back: @escaping @MainActor () -> Void) -> some View {
        let deviceName: String = {
            if case .device(_, let host) = of,
               let row = pages.devices?.rows.first(where: { $0.host == host }) {
                return row.name
            }
            return ""
        }()
        let subject = FilesSubject(device: deviceName, agent: false)
        switch tool {
        case .files:
            CoreFolderPage(files: mirror.shared.files[of], of: of, asked: "", subject: subject)
        case .folder(let path):
            CoreFolderPage(files: mirror.shared.files[of], of: of, asked: path, subject: subject)
        case .file(let fileId):
            CoreFilePage(files: mirror.shared.files[of], of: of, fileId: fileId, subject: subject)
        default:
            PagePlaceholder(.waiting(String(localized: "Reading files")), identifier: "folder")
        }
    }
}
