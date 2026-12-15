import AmuxAppCore
import AmuxPreview
import AmuxValues
import AmuxWords
import SwiftUI
import WebKit

/// A page in the tool window: pages of the agent's workspace, where
/// `localhost` means the device the workspace is on, or an `.html` file
/// from the chat. A bar with back, forward, reload, the address and a menu;
/// under it, while a load runs, a hairline of progress; then the page, or
/// in its place why it did not load.
struct PreviewPane: View {
    let chat: ChatId
    let page: PageView
    /// The device the agent's pages open on, when they can.
    let device: String?
    let web: PageWeb

    @Environment(\.desk) private var desk
    @State private var typing = ""
    @FocusState private var editing: Bool

    var body: some View {
        VStack(spacing: 0) {
            bar
            ZStack(alignment: .top) {
                Rectangle().fill(Palette.line).frame(height: 0.5)
                if web.loading, web.progress < 1 {
                    GeometryReader { proxy in
                        Rectangle().fill(Palette.accent)
                            .frame(width: proxy.size.width * max(0.08, web.progress), height: 2)
                    }
                    .frame(height: 2)
                    .transition(.opacity)
                }
            }
            .frame(height: 2, alignment: .top)
            if let address = page.notice {
                PreviewNotice(
                    words: previewNotice(
                        address: address, device: deviceName, thisDevice: "Mac",
                        loopback: page.here ? .thisDevice : .blocked),
                    learnMore: true, dismiss: page.dismiss)
            } else if page.reloaded {
                PreviewNotice(words: previewReloaded(device: deviceName), learnMore: false, dismiss: page.dismiss)
            }
            ZStack {
                PageWebView(web: web)
                    .opacity(page.failure == nil ? 1 : 0)
                if let failure = page.failure {
                    PreviewFailureView(failure: failure, device: deviceName, retry: page.reload)
                } else if page.go == nil, case .preview = page.kind {
                    ToolMessage(
                        symbol: .globe, title: "Open a page on \(deviceName)",
                        detail: "Type a port like 5173, or an address.\n"
                            + "Here, localhost means \(deviceName).")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Palette.content)
        .onChange(of: page, initial: true) { _, page in
            web.act = { [desk, chat] in desk.act(.previews(chat, $0)) }
            web.follow(page)
        }
    }

    private var deviceName: String {
        if case .preview(let device, _, _, _, _) = page.kind { return device }
        return device ?? String(localized: "its device")
    }

    private var label: String {
        if case .preview(_, _, let label, _, _) = page.kind { return label }
        return ""
    }

    private var bar: some View {
        HStack(spacing: 2) {
            BarButton(symbol: .chevronLeft, help: "Back", disabled: !web.canGoBack) { web.goBack() }
            BarButton(symbol: .chevronRight, help: "Forward", disabled: !web.canGoForward) { web.goForward() }
            BarButton(
                symbol: .refreshCw, help: page.reload.why.map(ChatWords.why) ?? "Reload", size: 14,
                disabled: page.reload.ready == nil
            ) {
                desk.press(page.reload)
            }
            addressField
                .padding(.horizontal, 6)
            Menu {
                ActButton("Copy Address", page.copyAddress)
                ActButton("Reload", page.reload)
            } label: {
                Icon(.ellipsis, size: 16, optical: false)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 28, height: 26)
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("More")
        }
        .padding(.horizontal, 6)
        .frame(height: 38)
    }

    /// The address as `localhost` reads it, with the workspace beside it;
    /// typing a port or an address opens it.
    private var addressField: some View {
        HStack(spacing: 6) {
            Icon(.globe, size: 13).foregroundStyle(Palette.textTertiary)
            TextField("Port or address", text: $typing)
                .textFieldStyle(.plain)
                .font(.ui(.body))
                .focused($editing)
                .keysTarget(.address(chat, page.id), focused: $editing)
                .onSubmit {
                    desk.act(.previews(chat, .go(page: page.id, typed: typing)))
                    editing = false
                }
            // A file's address is its name already.
            if !label.isEmpty, label != page.address {
                Text(label)
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textTertiary)
                    .lineLimit(1)
                    .help("Pages of \(label) on \(deviceName)")
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 26)
        .background(
            RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                .fill(Palette.hover))
        .onAppear { typing = page.address }
        .onChange(of: page.address) { _, address in if !editing { typing = address } }
        .onChange(of: editing) { _, now in if !now { typing = page.address } }
    }
}

/// A page's web view, once it has one.
private struct PageWebView: View {
    let web: PageWeb

    var body: some View {
        if let view = web.webView {
            Hosted(view: view)
        } else {
            Color.clear
        }
    }

    private struct Hosted: NSViewRepresentable {
        let view: WKWebView
        func makeNSView(context: Context) -> WKWebView { view }
        func updateNSView(_ nsView: WKWebView, context: Context) {}
    }
}

/// Said over a page: that it called a literal loopback address, which
/// means this Mac rather than the workspace's device, or that it loaded
/// again after the app was away.
struct PreviewNotice: View {
    let words: String
    let learnMore: Bool
    let dismiss: Offer

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(.triangleAlert, size: 13).foregroundStyle(Palette.caution)
            Group {
                if learnMore {
                    Text(words) + Text(" ") + Text("[Learn more](\(previewGuide.absoluteString))")
                } else {
                    Text(words)
                }
            }
            .font(.ui(.meta))
            .foregroundStyle(Palette.text)
            .tint(Palette.accent)
            .frame(maxWidth: .infinity, alignment: .leading)
            ActButton(dismiss) {
                Icon(.x, size: 12, optical: false)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 18, height: 18)
                    .contentShape(Rectangle())
            }
            .buttonStyle(HoverButtonStyle())
            .help("Dismiss")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(Palette.caution.opacity(0.10))
        .overlay(alignment: .bottom) { Rectangle().fill(Palette.line).frame(height: 0.5) }
    }
}

/// Why a page did not load, in place of WebKit's error page.
struct PreviewFailureView: View {
    let failure: PageProblem
    let device: String
    let retry: Offer

    var body: some View {
        let (title, detail) = Self.words(failure, device: device)
        ToolMessage(symbol: symbol, title: title, detail: detail) {
            ActButton("Try Again", retry)
                .controlSize(.large)
                .padding(.top, 6)
        }
    }

    private var symbol: AmuxIcon {
        switch failure {
        case .nothingListening: .server
        case .unreachable: .offline
        case .planLapsed: .cloud
        case .tunnelsOff: .settings
        case .notTheDevice: .shieldAlert
        case .refused, .notLoaded, .stopped, .noProxy: .triangleAlert
        }
    }

    static func words(_ failure: PageProblem, device: String) -> (String, String) {
        switch failure {
        case .nothingListening(let port):
            (
                String(localized: "Nothing is running on port \(port)"),
                String(
                    localized:
                        "Nothing on \(device) is listening on localhost:\(port). Start the server there, or ask the agent to, then reload."
                )
            )
        case .planLapsed:
            (
                String(localized: "\(device) is reachable only through the relay"),
                String(
                    localized:
                        "Previews through the relay need a subscription. On the same network as \(device), they connect directly."
                )
            )
        case .notTheDevice(let address):
            (
                String(localized: "\(address) isn’t on \(device)"),
                String(localized: "A preview reaches only \(device)’s own localhost and names under .localhost.")
            )
        case .tunnelsOff:
            (
                String(localized: "Previews are off on \(device)"),
                String(localized: "Switch on the Tunnels experiment in \(device)’s settings to preview its pages.")
            )
        case .unreachable:
            (
                String(localized: "\(device) can’t be reached"),
                String(localized: "The preview loads again once \(device) is back online.")
            )
        case .refused(let address, let said):
            (String(localized: "\(address) didn’t load"), said)
        case .notLoaded(let said):
            (String(localized: "This page didn’t load"), said)
        case .stopped:
            (
                String(localized: "This page stopped"),
                String(localized: "It crashed or ran out of memory twice in a row. Reload to try it again.")
            )
        case .noProxy(let said):
            (String(localized: "Pages can’t open on this Mac"), said)
        }
    }
}

/// Words in the middle of a tool that has nothing else to show, with what
/// can be done about it under them.
struct ToolMessage<Actions: View>: View {
    let symbol: AmuxIcon
    let title: String
    let detail: String
    @ViewBuilder var actions: Actions

    var body: some View {
        VStack(spacing: 10) {
            Icon(symbol, size: 28).foregroundStyle(Palette.textTertiary)
            Text(title)
                .font(.ui(.title, weight: .semibold))
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.center)
            Text(detail)
                .font(.ui(.body))
                .foregroundStyle(Palette.textSecondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)
            actions
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.content)
    }
}

extension ToolMessage where Actions == EmptyView {
    init(symbol: AmuxIcon, title: String, detail: String) {
        self.init(symbol: symbol, title: title, detail: detail) { EmptyView() }
    }
}
