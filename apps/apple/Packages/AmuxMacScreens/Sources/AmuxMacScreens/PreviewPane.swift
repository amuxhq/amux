import AmuxPreview
import AmuxValues
import AmuxWords
import SwiftUI

/// A browser tab in the tool window: pages of the agent's workspace, where
/// `localhost` means the device the workspace is on, or an `.html` file
/// from the chat. A bar with back, forward, reload, the address and a menu
/// with the real address; under it, while a load runs, a hairline of
/// progress; then the page, or in its place why it did not load.
public struct PreviewPane: View {
    let page: PreviewPage
    @State private var typing = ""
    @FocusState private var editing: Bool

    public init(page: PreviewPage) {
        self.page = page
    }

    public var body: some View {
        VStack(spacing: 0) {
            bar
            ZStack(alignment: .top) {
                Rectangle().fill(Palette.line).frame(height: 0.5)
                if page.loading, page.progress < 1 {
                    GeometryReader { proxy in
                        Rectangle().fill(Palette.accent)
                            .frame(width: proxy.size.width * max(0.08, page.progress), height: 2)
                    }
                    .frame(height: 2)
                    .transition(.opacity)
                }
            }
            .frame(height: 2, alignment: .top)
            if let address = page.notice {
                PreviewNotice(
                    address: address, device: page.device, loopback: page.loopback, dismiss: page.dismissNotice)
            }
            ZStack {
                PreviewWebView(page: page)
                    .opacity(page.failure == nil ? 1 : 0)
                if let failure = page.failure {
                    PreviewFailureView(failure: failure, retry: page.reload)
                } else if page.blank {
                    ToolMessage(
                        symbol: .globe, title: "Open a page on \(page.device)",
                        detail: "Type a port like 5173, or an address.\n"
                            + "Here, localhost means \(page.device).")
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Palette.content)
    }

    private var bar: some View {
        HStack(spacing: 2) {
            BarButton(symbol: .chevronLeft, help: "Back", disabled: !page.canGoBack) { page.goBack() }
            BarButton(symbol: .chevronRight, help: "Forward", disabled: !page.canGoForward) { page.goForward() }
            BarButton(symbol: .refreshCw, help: "Reload", size: 14, disabled: page.blank) { page.reload() }
            addressField
                .padding(.horizontal, 6)
            Menu {
                Button("Copy Address") {
                    guard let address = page.realAddress else { return }
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(address, forType: .string)
                }
                .disabled(page.realAddress == nil)
                Button("Reload") { page.reload() }
                    .disabled(page.blank)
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
                .onSubmit {
                    page.submit(typing)
                    editing = false
                }
            // A file's address is its name already.
            if !page.label.isEmpty, page.label != page.address {
                Text(page.label)
                    .font(.ui(.meta))
                    .foregroundStyle(Palette.textTertiary)
                    .lineLimit(1)
                    .help("Pages of \(page.label) on \(page.device)")
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 26)
        .background(
            RoundedRectangle(cornerRadius: Radius.control, style: .continuous)
                .fill(Palette.hover))
        .onAppear {
            typing = page.address
            editing = page.blank
        }
        .onChange(of: page.address) { _, address in if !editing { typing = address } }
        .onChange(of: editing) { _, now in if !now { typing = page.address } }
    }
}

/// Said when a page calls a literal loopback address, which means this Mac
/// rather than the workspace's device.
struct PreviewNotice: View {
    let address: String
    let device: String
    let loopback: PreviewPage.Loopback
    let dismiss: @MainActor () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(.triangleAlert, size: 13).foregroundStyle(Palette.caution)
            (Text(previewNotice(address: address, device: device, thisDevice: "Mac", loopback: loopback)) + Text(" ")
                + Text("[Learn more](\(previewGuide.absoluteString))"))
                .font(.ui(.meta))
                .foregroundStyle(Palette.text)
                .tint(Palette.accent)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: dismiss) {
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
    let failure: PreviewFailure
    let retry: @MainActor () -> Void

    var body: some View {
        ToolMessage(symbol: symbol, title: failure.title, detail: failure.detail) {
            Button("Try Again", action: retry)
                .controlSize(.large)
                .padding(.top, 6)
        }
    }

    private var symbol: AmuxIcon {
        switch failure.kind {
        case .nothingListening: .server
        case .unreachable: .offline
        case .planLapsed: .cloud
        case .tunnelsOff: .settings
        case .notTheDevice: .shieldAlert
        case .failed: .triangleAlert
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
