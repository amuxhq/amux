import AmuxValues
import AmuxWords
import SwiftUI

/// Stops trusting a device, with true on the person's others too, answering
/// why not when that failed.
public typealias Unpair = @MainActor ([UInt8], Bool) async -> String?

/// The confirmation before a device is unpaired, as a sheet on the window.
///
/// It leads with what the other device loses, since a lost phone is why most
/// people are here. It stays up until the device is gone from the list, and
/// says so when that fails: somebody who unpairs a lost phone has to know
/// whether it worked.
public struct UnpairSheet: View {
    let host: HostView
    let now: Date
    let unpair: Unpair
    let done: @MainActor () -> Void
    @State private var othersToo = true
    @State private var working = false
    @State private var failure: String?

    public init(
        host: HostView, now: Date, failure: String? = nil, unpair: @escaping Unpair,
        done: @escaping @MainActor () -> Void
    ) {
        self.host = host
        self.now = now
        self.unpair = unpair
        self.done = done
        _failure = State(initialValue: failure)
    }

    public var body: some View {
        let name = PlaceNames.host(host.name)
        VStack(alignment: .leading, spacing: 18) {
            HStack(alignment: .top, spacing: 14) {
                Icon(HostWords.symbol(host), size: 18)
                    .foregroundStyle(Palette.textSecondary)
                    .frame(width: 36, height: 36)
                    .background(
                        RoundedRectangle(cornerRadius: Radius.well, style: .continuous).fill(Color.primary.opacity(0.065)))
                VStack(alignment: .leading, spacing: 6) {
                    Text("Unpair \(name)?")
                        .font(.ui(.title, weight: .semibold))
                        .fixedSize(horizontal: false, vertical: true)
                    Text(DeviceWords.unpairing(host, now: now))
                        .font(.ui(.body))
                        .foregroundStyle(Palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                    OthersTick(what: .unpair, names: host.unpairOthers, on: $othersToo)
                        .padding(.top, 8)
                    if let failure {
                        Text("It’s still paired: \(failure)")
                            .font(.ui(.body))
                            .foregroundStyle(Palette.failure)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.top, 4)
                    }
                }
            }
            HStack(spacing: 8) {
                if working { ProgressView().controlSize(.small).accessibilityLabel("Unpairing") }
                Spacer()
                Button("Cancel", role: .cancel, action: done)
                    .buttonStyle(PillButtonStyle())
                    .keyboardShortcut(.cancelAction)
                Button(failure == nil ? "Unpair" : "Try Again", role: .destructive) { begin() }
                    .buttonStyle(PillButtonStyle(prominent: true, destructive: true))
                    .disabled(working)
            }
        }
        .padding(20)
        .frame(width: 440)
        .textTiers()
        .background(Palette.raised)
    }

    private func begin() {
        working = true
        failure = nil
        Task {
            failure = await unpair(host.hostId, othersToo && !host.unpairOthers.isEmpty)
            working = false
            if failure == nil { done() }
        }
    }
}

extension View {
    /// Asks before unpairing the device `host` holds, on a sheet over this
    /// view's window.
    func asksToUnpair(_ host: Binding<HostView?>, now: Date, unpair: @escaping Unpair) -> some View {
        sheet(isPresented: Binding(get: { host.wrappedValue != nil }, set: { if !$0 { host.wrappedValue = nil } })) {
            if let asked = host.wrappedValue {
                UnpairSheet(host: asked, now: now, unpair: unpair) { host.wrappedValue = nil }
            }
        }
    }
}
