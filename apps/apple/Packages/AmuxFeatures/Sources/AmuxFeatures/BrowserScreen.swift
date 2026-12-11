import AmuxDesign
import AmuxPreview
import AmuxValues
import AmuxWords
import SwiftUI

/// A page of an agent's workspace, where `localhost` means the device the
/// workspace is on, or an `.html` file from its chat, pushed over the chat.
/// Under the bar, the address as `localhost` reads it with the workspace
/// beside it, which takes a port or an address typed in; a hairline of
/// progress while a page loads; then the page, or why it did not load.
/// Back and forward are the web view's edge swipes and the menu's.
public struct BrowserScreen: View {
    @Environment(\.design) private var design
    @Environment(\.scenePhase) private var scenePhase
    let page: PreviewPage
    @State private var typing = ""
    @FocusState private var editing: Bool

    public init(page: PreviewPage) {
        self.page = page
    }

    public var body: some View {
        ZStack(alignment: .top) {
            Ground()
            VStack(spacing: 0) {
                address
                progress
                if let said = page.reloaded {
                    reloaded(said)
                }
                if let called = page.notice {
                    notice(called)
                }
                ZStack {
                    PreviewWebView(page: page)
                        .opacity(page.failure == nil ? 1 : 0)
                        .ignoresSafeArea(edges: .bottom)
                    if let failure = page.failure {
                        failed(failure)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .navigationTitle(page.title.isEmpty ? page.label : page.title)
        .navigationBarTitleDisplayMode(.inline)
        .backBar()
        .toolbar { bar }
        .accessibilityElement(children: .contain)
        .reported("browser", value: reported)
        .onChange(of: scenePhase) { _, phase in if phase == .active { page.resumed() } }
    }

    /// Said when the page loaded again because the app was away long
    /// enough for its connections to close.
    private func reloaded(_ said: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            Icon(.refreshCw, size: 15, fixed: true).foregroundStyle(design.inkMuted.color)
            Text(verbatim: said)
                .designFont(.caption, design)
                .foregroundStyle(design.ink.color)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: page.dismissReloaded) {
                Icon(.x, size: 15, fixed: true)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Dismiss")
            .identified("browser.reloaded.dismiss", label: String(localized: "Dismiss"))
        }
        .padding(.leading, design.metrics.gutter)
        .padding(.trailing, Space.s)
        .padding(.vertical, Space.xs)
        .background(design.raised.color)
        .overlay(alignment: .bottom) {
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
        }
        .identified("browser.reloaded", value: said)
    }

    /// What a journey reads of the page: its title once it has one, else
    /// why it did not load.
    private var reported: String {
        if let failure = page.failure { return "failed: \(failure.title)" }
        return page.title
    }

    @ToolbarContentBuilder
    private var bar: some ToolbarContent {
        ToolbarItem(placement: .topBarTrailing) {
            Button { page.reload() } label: {
                Icon(.refreshCw, fixed: true).foregroundStyle(design.ink.color)
            }
            .accessibilityLabel("Reload")
            .identified("browser.reload", label: String(localized: "Reload"))
        }
        ToolbarItem(placement: .topBarTrailing) {
            Menu {
                Button { page.goBack() } label: { Label("Back", icon: .arrowLeft) }
                    .disabled(!page.canGoBack)
                Button { page.goForward() } label: { Label("Forward", icon: .arrowRight) }
                    .disabled(!page.canGoForward)
                Button {
                    UIPasteboard.general.string = page.realAddress
                } label: {
                    Label("Copy Address", icon: .copy)
                }
                .disabled(page.realAddress == nil)
            } label: {
                Icon(.ellipsis, fixed: true).foregroundStyle(design.ink.color)
            }
            .accessibilityLabel("More")
            .identified("browser.more", label: String(localized: "More"))
        }
    }

    /// The address as `localhost` reads it, with the workspace beside it.
    private var address: some View {
        HStack(spacing: Space.s) {
            Icon(.globe, size: 15, fixed: true).foregroundStyle(design.inkFaint.color)
            TextField(String(localized: "Port or address"), text: $typing)
                .designFont(.body, design)
                .foregroundStyle(design.ink.color)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .focused($editing)
                .onSubmit {
                    page.submit(typing)
                    editing = false
                }
                .identified("browser.address", value: page.address)
            if !page.label.isEmpty, page.label != page.address, !editing {
                Text(verbatim: page.label)
                    .designFont(.caption, design)
                    .foregroundStyle(design.inkFaint.color)
                    .lineLimit(1)
                    .accessibilityLabel(String(localized: "Pages of \(page.label) on \(page.device)"))
            }
        }
        .padding(.horizontal, Space.m)
        .frame(minHeight: 40)
        .background(
            RoundedRectangle(cornerRadius: design.metrics.controlRadius, style: .continuous)
                .fill(design.sunken.color))
        .padding(.horizontal, design.metrics.gutter)
        .padding(.vertical, Space.s)
        .onAppear { typing = page.address }
        .onChange(of: page.address) { _, address in if !editing { typing = address } }
        .onChange(of: editing) { _, now in if !now { typing = page.address } }
    }

    /// A hairline that fills as the page loads, gone once it has.
    private var progress: some View {
        ZStack(alignment: .leading) {
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
            if page.loading, page.progress < 1 {
                GeometryReader { proxy in
                    Rectangle().fill(design.accent.color)
                        .frame(width: proxy.size.width * max(0.08, page.progress), height: 2)
                }
            }
        }
        .frame(height: 2, alignment: .top)
    }

    /// Said when the page calls a literal loopback address, which reaches
    /// this phone rather than the workspace's device.
    private func notice(_ called: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s) {
            Icon(.triangleAlert, size: 15, fixed: true).foregroundStyle(design.inkMuted.color)
            (Text(
                previewNotice(
                    address: called, device: page.device, thisDevice: "iPhone", loopback: page.loopback))
                + Text(" ")
                + Text("[Learn more](\(previewGuide.absoluteString))"))
                .designFont(.caption, design)
                .foregroundStyle(design.ink.color)
                .tint(design.accent.color)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(action: page.dismissNotice) {
                Icon(.x, size: 15, fixed: true)
                    .foregroundStyle(design.inkMuted.color)
                    .frame(width: 32, height: 32)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("Dismiss")
            .identified("browser.notice.dismiss", label: String(localized: "Dismiss"))
        }
        .padding(.leading, design.metrics.gutter)
        .padding(.trailing, Space.s)
        .padding(.vertical, Space.xs)
        .background(design.raised.color)
        .overlay(alignment: .bottom) {
            Rectangle().fill(design.hairline.color).frame(height: design.metrics.hairline)
        }
        .identified("browser.notice", value: called)
    }

    /// Why the page did not load, in place of WebKit's own error page.
    private func failed(_ failure: PreviewFailure) -> some View {
        VStack(spacing: Space.s) {
            Icon(symbol(failure.kind), size: 30, fixed: true).foregroundStyle(design.inkFaint.color)
            Text(verbatim: failure.title)
                .designFont(.sectionTitle, design)
                .foregroundStyle(design.ink.color)
                .multilineTextAlignment(.center)
            Text(verbatim: failure.detail)
                .designFont(.detail, design)
                .foregroundStyle(design.inkMuted.color)
                .multilineTextAlignment(.center)
            Button(String(localized: "Try Again"), action: page.reload)
                .buttonStyle(.bordered)
                .tint(design.ink.color)
                .padding(.top, Space.s)
                .identified("browser.retry", label: String(localized: "Try Again"))
        }
        .padding(.horizontal, design.metrics.gutter * 2)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(design.ground.color)
        .identified("browser.failure", value: failure.title)
    }

    private func symbol(_ kind: PreviewProblemKind) -> AmuxIcon {
        switch kind {
        case .nothingListening: .server
        case .unreachable: .offline
        case .planLapsed: .cloud
        case .tunnelsOff: .settings
        case .notTheDevice: .shieldAlert
        case .failed: .triangleAlert
        }
    }
}
