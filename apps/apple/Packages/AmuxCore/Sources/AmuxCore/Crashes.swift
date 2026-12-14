import Foundation
import MetricKit
import Observation

/// Takes a crash of this app and sends it: the runtime of the profile on
/// screen, which keeps it as a report that says where the app stopped.
public protocol CrashReporting: Sendable {
    func reportCrash(_ diagnostic: Data) async -> Result<CrashKept, RuntimeFailure>
    func sendCrash(_ reportPath: String) async -> Result<ReportSent, RuntimeFailure>
}

/// This app's crashes, from the system's word of them to the person's.
///
/// The system describes a crash once, soon after the app next starts, which
/// can be before there is a profile to hand it to. So each is written to
/// `folder` first, and handed over when a profile opens.
@MainActor @Observable
public final class CrashStore {
    /// What the person is asked about their crashes.
    public enum Question: Equatable, Sendable {
        /// Whether to send them.
        case send
        /// They were to be sent and were not, and why.
        case notSent(String)

        /// Why they were not sent, when that is the question.
        public var notSent: String? {
            if case .notSent(let why) = self { why } else { nil }
        }
    }

    public private(set) var question: Question?

    @ObservationIgnored private let folder: URL
    @ObservationIgnored private var reporter: (any CrashReporting)?
    /// The crashes the question is about, where each is kept.
    @ObservationIgnored private var kept: [String] = []
    @ObservationIgnored private var handing = false
    @ObservationIgnored private var system: SystemCrashes?

    public init(folder: URL) {
        self.folder = folder
    }

    /// Starts listening to the system, which answers with any crash it has
    /// not told of yet.
    public func listen() {
        guard system == nil else { return }
        system = SystemCrashes(folder: folder) { [weak self] in
            Task { @MainActor in await self?.hand() }
        }
    }

    /// The profile on screen, nil once it closed. The crashes waiting go to
    /// it.
    public func report(to reporter: (any CrashReporting)?) async {
        self.reporter = reporter
        await hand()
    }

    private func hand() async {
        guard !handing, reporter != nil else { return }
        handing = true
        defer { handing = false }
        while let reporter, let file = waiting().first {
            let diagnostic = try? Data(contentsOf: file)
            // Gone before it is handed over: one that crashed the app again
            // here would otherwise do so at every launch.
            guard (try? FileManager.default.removeItem(at: file)) != nil else { return }
            guard let diagnostic, case .success(let crash) = await reporter.reportCrash(diagnostic)
            else { continue }
            if crash.ask {
                kept.append(crash.reportPath)
                if question == nil { question = .send }
            }
        }
    }

    private func waiting() -> [URL] {
        let files = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
        return (files ?? []).filter { $0.pathExtension == "json" }
    }

    /// The person said yes, or to try again.
    @discardableResult
    public func send() -> Task<Void, Never> {
        question = nil
        let sending = kept
        kept = []
        return Task { [reporter] in
            guard let reporter else { return }
            for path in sending {
                let why: String
                switch await reporter.sendCrash(path) {
                case .success(let sent) where sent.notSent.isEmpty: continue
                case .success(let sent): why = sent.notSent
                case .failure(let failure): why = failure.description
                }
                kept.append(path)
                question = .notSent(why)
            }
        }
    }

    /// The person said no. What is kept stays on the device.
    public func dismiss() {
        question = nil
        kept = []
    }
}

/// MetricKit's word of this app's crashes, written down as it comes.
private final class SystemCrashes: NSObject, MXMetricManagerSubscriber {
    /// The most kept waiting for a profile to open.
    private static let most = 10

    private let folder: URL
    private let arrived: @Sendable () -> Void

    init(folder: URL, arrived: @escaping @Sendable () -> Void) {
        self.folder = folder
        self.arrived = arrived
        super.init()
        MXMetricManager.shared.add(self)
    }

    func didReceive(_ payloads: [MXDiagnosticPayload]) {
        let crashes = payloads.flatMap { $0.crashDiagnostics ?? [] }
        guard !crashes.isEmpty else { return }
        let files = FileManager.default
        try? files.createDirectory(at: folder, withIntermediateDirectories: true)
        let waiting = (try? files.contentsOfDirectory(atPath: folder.path).count) ?? 0
        for crash in crashes.prefix(max(0, Self.most - waiting)) {
            let file = folder.appendingPathComponent("\(UUID().uuidString).json")
            try? crash.jsonRepresentation().write(to: file, options: .atomic)
        }
        arrived()
    }
}
