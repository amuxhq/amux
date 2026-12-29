import AmuxAppCore
import AmuxBridge
import AmuxFeatures
import AmuxCore
import AmuxMirror
import AmuxPhone
import AmuxPush
import AmuxShell
import AmuxValues
import AVFoundation
import Foundation
@preconcurrency import Speech
import UIKit
import UserNotifications
import os

/// What only iOS can do for the phone's core: keep things between runs, read
/// picked files and frozen screenshots, open links and system settings, share
/// files, listen via on-device Speech, sign in in ASWebAuthenticationSession,
/// browse the local network, manage push keys/tokens, and talk to StoreKit.
@MainActor
final class PhonePlatformImpl: PhonePlatform {
    weak var phone: Phone?
    let picked = PickedFiles()
    let store: any PhoneStoreClient
    let cloud: String
    /// Optional test hook overriding OAuth sign-in without opening a browser.
    var signInOverride: (@MainActor (String?) async -> SignInWent)?
    /// Presents a downloaded attachment in the in-app full-screen previewer.
    var onPreview: (@MainActor (URL) -> Void)?
    /// Frozen screenshots held by source number so the report page can show
    /// them and ReadPicture can black out hidden areas before sending.
    private struct HeldPicture: Sendable {
        let png: Data
        let scale: CGFloat
    }
    private var pictures: [UInt64: HeldPicture] = [:]

    func holdPicture(_ png: Data, scale: CGFloat = 1) -> UInt64 {
        pictures.removeAll()
        let source = picked.reserve()
        pictures[source] = HeldPicture(png: png, scale: max(1, scale))
        return source
    }

    func picture(_ source: UInt64) -> Data? {
        pictures[source]?.png
    }

    func clearPictures() {
        pictures.removeAll()
    }

    private let kept: URL
    private let discovery: LocalDiscovery?
    private let keeping = DispatchQueue(label: "amux-kept")
    private let reading = DispatchQueue(label: "amux-read", attributes: .concurrent)
    private var copies: [ByteKey: URL] = [:]
    private var lastPushToken: Data?
    private let dictation = CoreSpeechDictation()
    private var approvalsTask: Task<Void, Never>?
    private nonisolated static let log = Logger(subsystem: "sh.amux.app", category: "platform")

    init(
        kept: URL,
        cloud: String,
        discovery: LocalDiscovery?,
        store: any PhoneStoreClient = AppStoreFront()
    ) {
        self.kept = kept
        self.cloud = cloud
        self.discovery = discovery
        self.store = store
    }

    func startStoreWatch() {
        approvalsTask?.cancel()
        let store = store
        approvalsTask = Task { [weak self] in
            for purchase in await store.unfinished() {
                self?.phone?.host(.store(.bought(purchase)))
            }
            for await purchase in store.approvals() {
                guard !Task.isCancelled else { return }
                self?.phone?.host(.store(.bought(purchase)))
            }
        }
    }

    func stop() {
        approvalsTask?.cancel()
        approvalsTask = nil
        dictation.stop()
        pictures.removeAll()
    }

    func receivedPushToken(_ token: Data) {
        lastPushToken = token
        let hex = token.map { String(format: "%02x", $0) }.joined()
        #if AMUX_DEBUG_TOOLS
        let sandbox = true
        #else
        let sandbox = false
        #endif
        phone?.host(.pushToken(PushDevice(transport: .apns, sandbox: sandbox, token: hex)))
    }

    func refreshNotifications() {
        Task { [weak self] in
            let status = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
            guard let self else { return }
            let notifying: Notifying = switch status {
            case .authorized, .provisional, .ephemeral: .allowed
            case .denied: .denied
            case .notDetermined: .notAsked
            @unknown default: .notAsked
            }
            self.phone?.host(.notifying(notifying))
        }
    }

    func run(_ effect: Effect) {
        switch effect {
        case .openUrl(let url):
            if let url = URL(string: url) { UIApplication.shared.open(url) }
        case .openSettings(let page):
            openSettings(page)
        case .copy(let words):
            UIPasteboard.general.string = words
        case .readClipboard(let profile):
            // The system asks the person first where another app copied it.
            if UIPasteboard.general.hasStrings, let words = UIPasteboard.general.string {
                phone?.send(.act(.sandboxes(profile, .copied(words))))
            }
        case .readFile(let source):
            read(source) { $0 }
        case .readPicture(let source, let hidden):
            if let held = pictures[source] {
                reading.async { [weak phone] in
                    let result = Result { try Self.blackedOut(held.png, hidden, scale: held.scale) }
                    phone?.fileRead(source, result)
                }
            } else {
                read(source) { try Self.blackedOut($0, hidden) }
            }
        case .share(let path):
            shareItems([URL(filePath: path)])
        case .shareText(let text):
            shareItems([text])
        case .showFile(let blob):
            show(blob)
        case .editFile(let path), .revealFile(let path):
            shareItems([URL(filePath: path)])
        case .copyOut(let copy, let step):
            copyOut(copy, step)
        case .listen:
            dictation.start { [weak self] hearing in self?.phone?.host(.hearing(hearing)) }
        case .stopListening:
            dictation.stop()
        case .quit, .restart:
            break
        case .signIn(let hint):
            signIn(hint: hint)
        case .browse(let on):
            if on { discovery?.start() } else { discovery?.stop() }
        case .askToNotify:
            askToNotify()
        case .readPushToken:
            if let lastPushToken {
                receivedPushToken(lastPushToken)
            } else {
                UIApplication.shared.registerForRemoteNotifications()
            }
        case .notificationKey(let host, let make):
            notificationKey(host: host, make: make)
        case .forgetNotificationKey(let host):
            let name = Self.hostUUID(host)
            keeping.async {
                try? PushKeychain().removeKey(for: name)
            }
        case .storePlans:
            Task { [weak self, store] in
                let news = await store.plans()
                self?.phone?.host(.store(news))
            }
        case .buy(let product):
            Task { [weak self, store] in
                let news = await store.buy(product: product)
                self?.phone?.host(.store(news))
            }
        case .restorePurchases:
            Task { [weak self, store] in
                let news = await store.restore()
                self?.phone?.host(.store(news))
            }
        case .finishPurchase(let id):
            Task { [store] in await store.finish(id: id) }
        case .keep(let name, let bytes):
            keep(name, bytes)
        case .readKept(let name):
            if name == "local-network-explained",
               UserDefaults.standard.bool(forKey: "localNetworkExplained") {
                DispatchQueue.main.async { [weak self] in
                    self?.phone?.kept(name, Data([1]))
                }
                return
            }
            let file = kept.appending(path: name)
            keeping.async { [weak self] in
                let bytes = try? Data(contentsOf: file)
                DispatchQueue.main.async { self?.phone?.kept(name, bytes) }
            }
        case .pageFile(let request, let answer):
            PhonePageWebs.shared.answer(request, answer)
        case .keepPreviewData(let profile, let workspaces):
            PhonePageWebs.shared.keepData(profile, workspaces)
        case .openProxy, .closeProxy, .guardSecrets, .sayWhatOpens, .letIn, .endSession, .deleteAccount, .sharing, .wantNotifications,
            .registerDevice, .removeDevice, .recordPurchase, .refreshEntitlement:
            // Carried by the embedded driver itself.
            break
        }
    }

    // MARK: - Settings & notifications

    private func openSettings(_ page: SystemPage) {
        let string: String = switch page {
        case .notifications: UIApplication.openNotificationSettingsURLString
        case .app, .wiFi: UIApplication.openSettingsURLString
        }
        if let url = URL(string: string) { UIApplication.shared.open(url) }
    }

    private func askToNotify() {
        Task { [weak self] in
            let granted = (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge])) ?? false
            if granted { UIApplication.shared.registerForRemoteNotifications() }
            self?.refreshNotifications()
        }
    }

    private func notificationKey(host: Data, make: Bool) {
        let name = Self.hostUUID(host)
        keeping.async { [weak self] in
            let keys = PushKeychain()
            let key: AmuxAppCore.NotificationKey
            do {
                let held = try keys.key(for: name) ?? (make ? try keys.makeKey(for: name) : nil)
                key = held.map { .held($0.publicKey.rawRepresentation) } ?? .none
            } catch {
                key = .unreadable
            }
            DispatchQueue.main.async {
                self?.phone?.host(.notificationKey(host: host, key: key))
            }
        }
    }

    private static func hostUUID(_ bytes: Data) -> String {
        guard bytes.count == 16 else { return bytes.map { String(format: "%02x", $0) }.joined() }
        let b = [UInt8](bytes)
        let uuid = uuid_t(b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15])
        return UUID(uuid: uuid).uuidString.lowercased()
    }

    // MARK: - Kept files

    private func keep(_ name: String, _ bytes: Data?) {
        let file = kept.appending(path: name)
        keeping.async {
            do {
                if let bytes {
                    try FileManager.default.createDirectory(
                        at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
                    try bytes.write(to: file, options: .atomic)
                } else {
                    try? FileManager.default.removeItem(at: file)
                }
            } catch {
                Self.log.error("could not keep \(name, privacy: .public): \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    // MARK: - Files, pictures & sharing

    private func read(_ source: UInt64, _ transform: @escaping @Sendable (Data) throws -> Data) {
        let picked = picked
        reading.async { [weak phone] in
            let read = picked.read(source).flatMap { bytes in Result { try transform(bytes) } }
            phone?.fileRead(source, read)
        }
    }

    nonisolated static func blackedOut(_ png: Data, _ hidden: [Area], scale: CGFloat = 1) throws -> Data {
        guard !hidden.isEmpty else { return png }
        guard let image = UIImage(data: png), let cg = image.cgImage else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let factor = scale > 0 ? scale : 1
        let height = CGFloat(cg.height)
        guard let context = CGContext(
            data: nil, width: cg.width, height: cg.height, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw CocoaError(.fileWriteUnknown) }
        context.draw(cg, in: CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
        context.setFillColor(UIColor.black.cgColor)
        for area in hidden {
            context.fill(CGRect(
                x: area.x * factor,
                y: height - (area.y + area.height) * factor,
                width: area.width * factor,
                height: area.height * factor
            ))
        }
        guard let painted = context.makeImage(), let data = UIImage(cgImage: painted).pngData() else {
            throw CocoaError(.fileWriteUnknown)
        }
        return data
    }

    private func show(_ blob: BlobRef) {
        guard let bytes = phone?.blob(blob.hash) else { return }
        let folder = FileManager.default.temporaryDirectory.appending(path: "amux-files/\(UUID().uuidString)")
        let file = folder.appending(path: blob.name.isEmpty ? "file" : blob.name)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try bytes.write(to: file)
            if let onPreview {
                onPreview(file)
            } else {
                shareItems([file])
            }
        } catch {
            Self.log.error("could not show file: \(error.localizedDescription, privacy: .public)")
        }
    }

    private func copyOut(_ copy: ByteKey, _ step: CopyStep) {
        switch step {
        case .ask(let name):
            let folder = FileManager.default.temporaryDirectory.appending(path: "amux-copies/\(UUID().uuidString)")
            let target = folder.appending(path: name)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            phone?.host(.copyOut(copy: copy, said: .to(target.path)))
        case .bytes(let bytes):
            guard let part = partFile(copy) else { return }
            keeping.async { [weak self] in
                do {
                    let handle = try FileHandle(forWritingTo: part)
                    try handle.seekToEnd()
                    try handle.write(contentsOf: bytes)
                    try handle.close()
                } catch {
                    Task { @MainActor in self?.copyFailed(copy, error) }
                }
            }
        case .held(let key):
            guard let bytes = phone?.file(key)?.bytes() else {
                copyFailed(copy, CocoaError(.fileNoSuchFile))
                return
            }
            guard let part = partFile(copy) else { return }
            keeping.async { [weak self] in
                do { try bytes.write(to: part) } catch { Task { @MainActor in self?.copyFailed(copy, error) } }
            }
        case .save(let to):
            guard let part = partFile(copy) else { return }
            copies.removeValue(forKey: copy)
            let target = URL(filePath: to)
            keeping.async { [weak self] in
                do {
                    try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
                    if FileManager.default.fileExists(atPath: target.path) {
                        _ = try FileManager.default.replaceItemAt(target, withItemAt: part)
                    } else {
                        try FileManager.default.moveItem(at: part, to: target)
                    }
                    Task { @MainActor in
                        self?.shareItems([target])
                        self?.phone?.host(.copyOut(copy: copy, said: .done))
                    }
                } catch {
                    Task { @MainActor in self?.copyFailed(copy, error) }
                }
            }
        case .share(let name):
            guard let part = partFile(copy) else { return }
            copies.removeValue(forKey: copy)
            let named = part.deletingLastPathComponent().appending(path: name)
            keeping.async { [weak self] in
                do {
                    try FileManager.default.moveItem(at: part, to: named)
                    Task { @MainActor in
                        self?.shareItems([named])
                        self?.phone?.host(.copyOut(copy: copy, said: .done))
                    }
                } catch {
                    Task { @MainActor in self?.copyFailed(copy, error) }
                }
            }
        case .drop:
            if let part = copies.removeValue(forKey: copy) {
                keeping.async { try? FileManager.default.removeItem(at: part) }
            }
        }
    }

    private func partFile(_ copy: ByteKey) -> URL? {
        if let existing = copies[copy] { return existing }
        let folder = FileManager.default.temporaryDirectory.appending(path: "amux-copies/\(UUID().uuidString)")
        let part = folder.appending(path: "part")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            FileManager.default.createFile(atPath: part.path, contents: nil)
        } catch {
            copyFailed(copy, error)
            return nil
        }
        copies[copy] = part
        return part
    }

    private func copyFailed(_ copy: ByteKey, _ error: any Error) {
        if let part = copies.removeValue(forKey: copy) { try? FileManager.default.removeItem(at: part) }
        phone?.host(.copyOut(copy: copy, said: .failed(error.localizedDescription)))
    }

    private func shareItems(_ items: [Any]) {
        guard let top = Self.topViewController() else { return }
        let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
        sheet.popoverPresentationController?.sourceView = top.view
        top.present(sheet, animated: true)
    }

    private static func topViewController() -> UIViewController? {
        let windows = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .flatMap(\.windows)
        var top = (windows.first { $0.isKeyWindow } ?? windows.first)?.rootViewController
        while let presented = top?.presentedViewController { top = presented }
        return top
    }

    // MARK: - Sign in

    private func signIn(hint: String?) {
        Task { [weak self] in
            guard let self else { return }
            let went: SignInWent
            if let override = self.signInOverride {
                went = await override(hint)
            } else {
                went = await self.liveSignIn(cloud: self.cloud, hint: hint)
            }
            self.phone?.host(.account(.signIn(went)))
        }
    }

    private func liveSignIn(cloud: String, hint: String?) async -> SignInWent {
        let start = await Task.detached { accountRequest(request: .startSignIn(cloud: cloud, loginHint: hint)) }.value
        guard case .signInPage(let page) = start, let url = URL(string: page.url) else {
            return .failed(Self.words(start))
        }
        let returned: URL
        do {
            returned = try await WebSignIn().present(url, callbackScheme: page.callbackScheme)
        } catch let error as WebSignInError {
            switch error {
            case .cancelled: return .cancelled
            case .failed(let why): return .failed(why)
            }
        } catch {
            return .failed(error.localizedDescription)
        }
        let finish = await Task.detached {
            accountRequest(request: .finishSignIn(cloud: cloud, page: page, callback: returned.absoluteString))
        }.value
        guard case .signedIn(let issued) = finish else { return .failed(Self.words(finish)) }
        return .signedIn(
            SignedIn(service: cloud, subject: issued.account, email: issued.email, sessionToken: issued.token))
    }

    private static func words(_ reply: AccountReply) -> String {
        if case .failed(let failure) = reply { return String(describing: failure) }
        return "The account service answered something this app does not read."
    }
}

/// On-device Speech dictation feeding `HostNews.hearing(...)` directly to the core.
@MainActor
private final class CoreSpeechDictation {
    private var engine: AVAudioEngine?
    private var recognition: SFSpeechRecognitionTask?
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var preparation: Task<Void, Never>?
    private var generation = 0
    private var ownsAudio = false
    private var tell: (@MainActor (Hearing) -> Void)?

    func start(tell: @escaping @MainActor (Hearing) -> Void) {
        stop()
        self.tell = tell
        let recognizer = SFSpeechRecognizer()
        guard let recognizer, recognizer.isAvailable, recognizer.supportsOnDeviceRecognition else {
            tell(.unavailable)
            return
        }
        let current = generation
        preparation = Task { [weak self] in
            guard let self else { return }
            if SFSpeechRecognizer.authorizationStatus() == .notDetermined {
                _ = await withCheckedContinuation { continuation in
                    SFSpeechRecognizer.requestAuthorization { @Sendable status in
                        continuation.resume(returning: status == .authorized)
                    }
                }
            }
            guard current == generation, !Task.isCancelled else { return }
            guard SFSpeechRecognizer.authorizationStatus() == .authorized else {
                tell(.denied)
                return
            }
            if AVAudioApplication.shared.recordPermission == .undetermined {
                _ = await AVAudioApplication.requestRecordPermission()
            }
            guard current == generation, !Task.isCancelled else { return }
            guard AVAudioApplication.shared.recordPermission == .granted else {
                tell(.denied)
                return
            }
            do {
                let session = AVAudioSession.sharedInstance()
                try session.setCategory(.record, mode: .measurement, options: .duckOthers)
                try session.setActive(true)
                ownsAudio = true
                let engine = AVAudioEngine()
                let request = SFSpeechAudioBufferRecognitionRequest()
                request.requiresOnDeviceRecognition = true
                request.shouldReportPartialResults = true
                let input = engine.inputNode
                let format = input.outputFormat(forBus: 0)
                guard format.sampleRate > 0, format.channelCount > 0 else {
                    stop()
                    tell(.unavailable)
                    return
                }
                self.engine = engine
                self.request = request
                input.installTap(onBus: 0, bufferSize: 1024, format: format) { @Sendable buffer, _ in
                    request.append(buffer)
                }
                engine.prepare()
                try engine.start()
                tell(.started)
                recognition = recognizer.recognitionTask(with: request) { @Sendable [weak self] result, error in
                    let text = result?.bestTranscription.formattedString
                    let final = result?.isFinal == true
                    let failed = error != nil
                    Task { @MainActor in
                        guard let self, current == self.generation else { return }
                        if let text { self.tell?(.heard(text)) }
                        if final || failed {
                            let callback = self.tell
                            self.stop()
                            callback?(.ended)
                        }
                    }
                }
            } catch {
                stop()
                tell(.ended)
            }
        }
    }

    func stop() {
        generation += 1
        preparation?.cancel()
        preparation = nil
        engine?.stop()
        if let engine { engine.inputNode.removeTap(onBus: 0) }
        engine = nil
        request?.endAudio()
        request = nil
        recognition?.cancel()
        recognition = nil
        tell = nil
        if ownsAudio {
            try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
            ownsAudio = false
        }
    }
}
