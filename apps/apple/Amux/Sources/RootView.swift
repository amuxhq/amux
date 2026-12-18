import AmuxAppCore
import AmuxCore
import AmuxDesign
import AmuxFeatures
import AmuxShell
import SwiftUI

/// The iPhone app's root view over `PhoneHost` and `PhoneShell`.
struct RootView: View {
    @EnvironmentObject private var delegate: AppDelegate
    private var host: PhoneHost { delegate.host }
    @Environment(\.scenePhase) private var phase

    var body: some View {
        scene
            .onChange(of: phase, initial: true) { _, now in
                host.setScenePhase(now)
            }
            .background { StaleNotifications(host: host) }
    }

    @ViewBuilder private var scene: some View {
        #if AMUX_DEBUG_TOOLS
        DrivenRoot { app }
            .onAppear {
                DoorHost.shared.adopt(delegate)
                if let link = DoorHost.linkAsLaunchAsks { host.open(url: link) }
            }
        #else
        app
        #endif
    }

    private var app: some View {
        HostedShell(host: host)
            .preferredColorScheme(colorScheme)
            .onOpenURL { host.open(url: $0) }
            .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
                if let url = activity.webpageURL { host.open(url: url) }
            }
            .onAppear { Signposts.emitWhenPresented(.shellPresented) }
    }

    private var colorScheme: ColorScheme? {
        switch host.mirror?.shared.pages.appearance?.wearing {
        case .light?: .light
        case .dark?: .dark
        case .system?, nil: nil
        }
    }
}

private struct HostedShell: View {
    let host: PhoneHost

    var body: some View {
        switch host.phase {
        case .starting:
            Ground()
        case .failed(let message):
            StoreFailureScreen(message: message) {
                host.start()
            }
            .surface()
        case .running(let phone):
            PhoneShell(mirror: phone.mirror)
                .environment(\.phone, host.doing)
                .attachmentPreview(Binding(get: { host.previewURL }, set: { host.previewURL = $0 }))
        }
    }
}

private struct StaleNotifications: View {
    let host: PhoneHost

    var body: some View {
        Color.clear
            .accessibilityHidden(true)
            .onChange(of: host.mirror?.shared.pages.agents?.notices.answered) { _, _ in
                host.clearSettledNotifications()
            }
            .onChange(of: host.activeProfile, initial: true) { _, _ in
                host.flushPending()
            }
            .onChange(of: host.mirror?.shared.pages.devicesAround.allCurrent, initial: true) { _, now in
                if now == true { host.markReconciled() }
            }
    }
}
