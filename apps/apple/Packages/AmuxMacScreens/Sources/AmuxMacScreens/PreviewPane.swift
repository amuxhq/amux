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
                PreviewNotice(address: address, device: page.device, dismiss: page.dismissNotice)
            }
            ZStack {
                PreviewWebView(page: page)
                    .opacity(page.failure == nil ? 1 : 0)
                if let failure = page.failure {
                    PreviewFailureView(failure: failure, retry: page.reload)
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
            BarButton(symbol: .refreshCw, help: "Reload", size: 14) { page.reload() }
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
        .onAppear { typing = page.address }
        .onChange(of: page.address) { _, address in if !editing { typing = address } }
        .onChange(of: editing) { _, now in if !now { typing = page.address } }
    }
}

/// Said when a page calls a literal loopback address, which reaches this
/// Mac rather than the workspace's device.
struct PreviewNotice: View {
    let address: String
    let device: String
    let dismiss: @MainActor () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Icon(.triangleAlert, size: 13).foregroundStyle(Palette.caution)
            (Text(previewNotice(address: address, device: device, thisDevice: "Mac")) + Text(" ")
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
        VStack(spacing: 10) {
            Icon(symbol, size: 28).foregroundStyle(Palette.textTertiary)
            Text(failure.title)
                .font(.ui(.title, weight: .semibold))
                .foregroundStyle(Palette.text)
                .multilineTextAlignment(.center)
            Text(failure.detail)
                .font(.ui(.body))
                .foregroundStyle(Palette.textSecondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)
            Button("Try Again", action: retry)
                .controlSize(.large)
                .padding(.top, 6)
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.content)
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

/// A new tab in the tool window: an address field for a page on the
/// agent's device, and a tile per tool. Typing a port (`5173`) or an
/// address (`localhost:3000/admin`) opens it in this tab's place.
public struct NewToolTab: View {
    /// The device pages open on; nil when the agent cannot be previewed.
    let device: String?
    /// Whether the agent has a folder of its own to review.
    let reviews: Bool
    let openTyped: @MainActor (String) -> Void
    let openReview: @MainActor () -> Void
    @State private var typing = ""
    @FocusState private var editing: Bool

    public init(
        device: String?, reviews: Bool, openTyped: @escaping @MainActor (String) -> Void,
        openReview: @escaping @MainActor () -> Void
    ) {
        self.device = device
        self.reviews = reviews
        self.openTyped = openTyped
        self.openReview = openReview
    }

    public var body: some View {
        VStack(spacing: 22) {
            if let device {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Open a page on \(device)")
                        .font(.ui(.title, weight: .semibold))
                        .foregroundStyle(Palette.text)
                    HStack(spacing: 8) {
                        Icon(.globe, size: 14).foregroundStyle(Palette.textTertiary)
                        TextField("Port or address, like 5173 or localhost:3000/admin", text: $typing)
                            .textFieldStyle(.plain)
                            .font(.ui(.row))
                            .focused($editing)
                            .onSubmit { if !typing.isEmpty { openTyped(typing) } }
                    }
                    .padding(.horizontal, 10)
                    .frame(height: 34)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.control, style: .continuous).fill(Palette.well))
                    Text("localhost here means \(device), through amux.")
                        .font(.ui(.meta))
                        .foregroundStyle(Palette.textTertiary)
                }
                .frame(maxWidth: 420)
            } else {
                Text("Pages of this agent’s device can’t be previewed: switch on Workspaces and Tunnels in the device’s experiments.")
                    .font(.ui(.body))
                    .foregroundStyle(Palette.textSecondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 360)
            }
            HStack(spacing: 12) {
                if reviews {
                    tile(.review, "Review", "The agent’s changes", action: openReview)
                }
                if device != nil {
                    tile(.globe, "Browser", "A page on the device") { editing = true }
                }
            }
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.content)
        .onAppear { editing = device != nil }
    }

    private func tile(
        _ symbol: AmuxIcon, _ title: String, _ detail: String, action: @escaping @MainActor () -> Void
    ) -> some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 6) {
                Icon(symbol, size: 18).foregroundStyle(Palette.textSecondary)
                Text(title).font(.ui(.body, weight: .medium)).foregroundStyle(Palette.text)
                Text(detail).font(.ui(.meta)).foregroundStyle(Palette.textTertiary)
            }
            .frame(width: 150, alignment: .leading)
            .padding(12)
            .background(
                RoundedRectangle(cornerRadius: Radius.card, style: .continuous).fill(Palette.card))
            .overlay(
                RoundedRectangle(cornerRadius: Radius.card, style: .continuous)
                    .strokeBorder(Palette.edge, lineWidth: 0.5))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}
