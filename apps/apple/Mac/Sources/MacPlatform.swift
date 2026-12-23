import AmuxAppCore
import AmuxBridge
import AmuxDesk
import AmuxMacScreens
import AmuxMirror
import AmuxValues
import AppKit
import AuthenticationServices
import MetricKit
import UniformTypeIdentifiers
import os

/// What only the Mac can do for the desk's core: keep things between runs,
/// open links and files, write what is copied off a device, sign in in the
/// system's browser, and start again as a newer app.
///
/// Every effect is done as the core says, and every answer goes back to it;
/// nothing here decides what the app does.
@MainActor
final class MacPlatform: DeskPlatform {
    weak var desk: Desk?
    let picked = PickedFiles()

    private let kept: URL
    /// Keeps and reads in the order asked, off the main thread.
    private let keeping = DispatchQueue(label: "amux-kept")
    private let reading = DispatchQueue(label: "amux-read", attributes: .concurrent)
    /// Files being brought here off a device: where each goes, and the
    /// file its bytes gather in until they are all there.
    private var copies: [ByteKey: (to: URL?, part: URL)] = [:]
    private var signing: SignInBrowser?
    /// Where the core's asks to post notifications go.
    weak var notices: AskNotices?
    private static let log = Logger(subsystem: "sh.amux.desktop", category: "platform")

    init(kept: URL) {
        self.kept = kept
    }

    func run(_ effect: Effect) {
        switch effect {
        case .quit:
            NSApplication.shared.terminate(nil)
        case .askToNotify:
            notices?.askToNotify()
        case .openUrl(let url):
            if let url = URL(string: url) { Outside.current.open(url) }
        case .copy(let words):
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(words, forType: .string)
        case .readFile(let source):
            read(source) { $0 }
        case .readPicture(let source, let hidden):
            read(source) { try Self.blackedOut($0, hidden) }
        case .share(let path):
            share(URL(filePath: path))
        case .showFile(let blob):
            show(blob)
        case .editFile(let path):
            edit(URL(filePath: path))
        case .revealFile(let path):
            Outside.current.reveal(URL(filePath: path))
        case .copyOut(let copy, let step):
            copyOut(copy, step)
        case .listen:
            // The Mac's composer takes dictation from the system's own
            // Dictation, in the field; the app does not listen itself.
            desk?.host(.hearing(.unavailable))
        case .stopListening:
            break
        case .restart(let quietly):
            MacApp.restart(quietly: quietly)
        case .signIn(let hint):
            signIn(hint: hint)
        case .endSession(let service, let token):
            Task.detached { _ = accountRequest(request: .signOut(cloud: service, token: token)) }
        case .deleteAccount:
            // The desk never offers to delete an account: the daemon holds
            // its sign-in, not the app.
            break
        case .keep(let name, let bytes):
            keep(name, bytes)
        case .readKept(let name):
            let file = file(name)
            // The first reads come as the desk is made, before it is
            // handed here, so it is looked for only once they are read.
            keeping.async {
                let bytes = try? Data(contentsOf: file)
                DispatchQueue.main.async { [weak self] in self?.desk?.kept(name, bytes) }
            }
        case .openProxy, .closeProxy:
            // The desk's driver serves previews itself.
            break
        case .pageFile(let request, let answer):
            PageRequests.shared.pageFile?(request, answer)
        case .keepPreviewData(let profile, let workspaces):
            PageRequests.shared.keepData?(profile, workspaces)
        case .browse, .openSettings, .shareText, .readPushToken, .notificationKey,
            .forgetNotificationKey, .storePlans, .buy, .restorePurchases, .finishPurchase,
            .sharing, .wantNotifications, .registerDevice, .removeDevice, .recordPurchase,
            .refreshEntitlement:
            // A phone's own services: the core asks for them only after a
            // phone reports its network, its notifications or opens the Pro
            // page. The Mac's daemon holds its account and settings itself.
            break
        }
    }

    // MARK: - Kept between runs

    private func file(_ name: String) -> URL {
        kept.appending(path: name)
    }

    private func keep(_ name: String, _ bytes: Data?) {
        let file = file(name)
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

    /// Waits until everything asked to be kept is.
    func finish() {
        keeping.sync {}
    }

    // MARK: - Files

    private func read(_ source: UInt64, _ made: @escaping @Sendable (Data) throws -> Data) {
        let picked = picked
        reading.async { [weak desk] in
            let read = picked.read(source).flatMap { bytes in Result { try made(bytes) } }
            desk?.fileRead(source, read)
        }
    }

    /// A picture with the parts the person hid painted over.
    private nonisolated static func blackedOut(_ png: Data, _ hidden: [Area]) throws -> Data {
        guard !hidden.isEmpty else { return png }
        guard let image = NSBitmapImageRep(data: png), let cg = image.cgImage else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let height = CGFloat(cg.height)
        guard
            let context = CGContext(
                data: nil, width: cg.width, height: cg.height, bitsPerComponent: 8, bytesPerRow: 0,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { throw CocoaError(.fileWriteUnknown) }
        context.draw(cg, in: CGRect(x: 0, y: 0, width: cg.width, height: cg.height))
        context.setFillColor(.black)
        for area in hidden {
            // The areas are measured from the top; CoreGraphics from the
            // bottom.
            context.fill(CGRect(x: area.x, y: height - area.y - area.height, width: area.width, height: area.height))
        }
        guard let painted = context.makeImage(),
            let data = NSBitmapImageRep(cgImage: painted).representation(using: .png, properties: [:])
        else { throw CocoaError(.fileWriteUnknown) }
        return data
    }

    private func share(_ url: URL) {
        guard let view = NSApplication.shared.keyWindow?.contentView else { return }
        let picker = NSSharingServicePicker(items: [url])
        let at = NSRect(x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1)
        picker.show(relativeTo: at, of: view, preferredEdge: .minY)
    }

    /// A file of a chat's, in the app that opens its kind.
    private func show(_ blob: BlobRef) {
        guard let bytes = desk?.blob(blob.hash) else { return }
        let folder = FileManager.default.temporaryDirectory.appending(path: "amux-files/\(UUID().uuidString)")
        var file = folder.appending(path: blob.name.isEmpty ? "file" : blob.name)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try bytes.write(to: file)
            // As what a browser fetched is: the system then asks before
            // anything in what an agent sent runs.
            var marks = URLResourceValues()
            marks.quarantineProperties = [kLSQuarantineTypeKey as String: kLSQuarantineTypeOtherAttachment as String]
            try file.setResourceValues(marks)
            Outside.current.open(file)
        } catch {
            Self.log.error("could not show a file: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// A folder in the app the person picked for folders; a file in that
    /// app when it is an editor, else in the app the person edits text in,
    /// never in one that would run it.
    private func edit(_ file: URL) {
        let apps = FolderAppChoice.shared.apps
        if (try? file.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true {
            return FolderAppChoice.open(file, in: apps.chosen)
        }
        if let editor = apps.editor { return FolderAppChoice.open(file, in: editor) }
        let workspace = NSWorkspace.shared
        let editors = workspace.urlsForApplications(toOpen: .plainText)
        let own = workspace.urlForApplication(toOpen: file).flatMap { editors.contains($0) ? $0 : nil }
        guard let editor = own ?? workspace.urlForApplication(toOpen: .plainText) else {
            return Outside.current.reveal(file)
        }
        Outside.current.openWith([file], editor)
    }

    // MARK: - Bringing a file here

    private func copyOut(_ copy: ByteKey, _ step: CopyStep) {
        switch step {
        case .ask(let name):
            let panel = NSSavePanel()
            panel.nameFieldStringValue = name
            let answer: (NSApplication.ModalResponse) -> Void = { [weak self] response in
                guard let self else { return }
                if response == .OK, let url = panel.url {
                    self.desk?.host(.copyOut(copy: copy, said: .to(url.path)))
                } else {
                    self.desk?.host(.copyOut(copy: copy, said: .nowhere))
                }
            }
            if let window = NSApplication.shared.keyWindow {
                panel.beginSheetModal(for: window, completionHandler: answer)
            } else {
                panel.begin(completionHandler: answer)
            }
        case .bytes(let bytes):
            guard let part = part(copy) else { return }
            keeping.async { [weak self] in
                do {
                    let handle = try FileHandle(forWritingTo: part)
                    try handle.seekToEnd()
                    try handle.write(contentsOf: bytes)
                    try handle.close()
                } catch {
                    Task { @MainActor in self?.failed(copy, error) }
                }
            }
        case .held(let key):
            guard let bytes = desk?.file(key)?.bytes() else {
                failed(copy, CocoaError(.fileNoSuchFile))
                return
            }
            guard let part = part(copy) else { return }
            keeping.async { [weak self] in
                do { try bytes.write(to: part) } catch { Task { @MainActor in self?.failed(copy, error) } }
            }
        case .save(let to):
            guard let part = part(copy) else { return }
            let target = URL(filePath: to)
            keeping.async { [weak self] in
                do {
                    if FileManager.default.fileExists(atPath: target.path) {
                        _ = try FileManager.default.replaceItemAt(target, withItemAt: part)
                    } else {
                        try FileManager.default.moveItem(at: part, to: target)
                    }
                    Task { @MainActor in
                        self?.copies[copy] = nil
                        self?.desk?.host(.copyOut(copy: copy, said: .done))
                    }
                } catch {
                    Task { @MainActor in self?.failed(copy, error) }
                }
            }
        case .share(let name):
            guard let part = part(copy) else { return }
            let named = part.deletingLastPathComponent().appending(path: name)
            keeping.async { [weak self] in
                do {
                    try FileManager.default.moveItem(at: part, to: named)
                    Task { @MainActor in
                        self?.copies[copy] = nil
                        self?.share(named)
                        self?.desk?.host(.copyOut(copy: copy, said: .done))
                    }
                } catch {
                    Task { @MainActor in self?.failed(copy, error) }
                }
            }
        case .drop:
            if let part = copies.removeValue(forKey: copy)?.part {
                keeping.async { try? FileManager.default.removeItem(at: part) }
            }
        }
    }

    /// The file a copy's bytes gather in, made on its first bytes.
    private func part(_ copy: ByteKey) -> URL? {
        if let part = copies[copy]?.part { return part }
        let folder = FileManager.default.temporaryDirectory.appending(path: "amux-copies/\(UUID().uuidString)")
        let part = folder.appending(path: "part")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            FileManager.default.createFile(atPath: part.path, contents: nil)
        } catch {
            failed(copy, error)
            return nil
        }
        copies[copy] = (nil, part)
        return part
    }

    private func failed(_ copy: ByteKey, _ error: any Error) {
        if let part = copies.removeValue(forKey: copy)?.part { try? FileManager.default.removeItem(at: part) }
        desk?.host(.copyOut(copy: copy, said: .failed(error.localizedDescription)))
    }

    // MARK: - Signing in

    private func signIn(hint: String?) {
        let cloud = MacApp.cloud
        Task {
            let went = await signIn(cloud: cloud, hint: hint)
            desk?.host(.account(.signIn(went)))
        }
    }

    private func signIn(cloud: String, hint: String?) async -> SignInWent {
        let start = await Task.detached { accountRequest(request: .startSignIn(cloud: cloud, loginHint: hint)) }.value
        guard case .signInPage(let page) = start, let url = URL(string: page.url) else {
            return .failed(Self.words(start))
        }
        let browser = SignInBrowser()
        signing = browser
        defer { signing = nil }
        let returned: URL
        switch await browser.open(url, callbackScheme: page.callbackScheme) {
        case .success(let url): returned = url
        case .failure(.cancelled): return .cancelled
        case .failure(.failed(let why)): return .failed(why)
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

/// The system's web sign-in sheet over the app's window.
@MainActor
private final class SignInBrowser: NSObject, ASWebAuthenticationPresentationContextProviding {
    enum Failure: Error {
        case cancelled
        case failed(String)
    }

    private var session: ASWebAuthenticationSession?

    func open(_ url: URL, callbackScheme: String) async -> Result<URL, Failure> {
        await withCheckedContinuation { done in
            let session = ASWebAuthenticationSession(url: url, callbackURLScheme: callbackScheme) { url, error in
                if let url { return done.resume(returning: .success(url)) }
                let cancelled = (error as? ASWebAuthenticationSessionError)?.code == .canceledLogin
                done.resume(returning: .failure(cancelled ? .cancelled : .failed(error?.localizedDescription ?? "")))
            }
            session.presentationContextProvider = self
            self.session = session
            if !session.start() { done.resume(returning: .failure(.failed("The sign-in page could not open."))) }
        }
    }

    nonisolated func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        MainActor.assumeIsolated {
            NSApplication.shared.keyWindow ?? NSApplication.shared.windows.first { $0.isVisible } ?? ASPresentationAnchor()
        }
    }
}

/// The app's own crashes, as the system writes them down at the next launch.
final class MacCrashes: NSObject, MXMetricManagerSubscriber {
    private let told: @MainActor (Data) -> Void

    init(told: @escaping @MainActor (Data) -> Void) {
        self.told = told
        super.init()
        MXMetricManager.shared.add(self)
    }

    func didReceive(_ payloads: [MXDiagnosticPayload]) {
        let crashes = payloads.flatMap { $0.crashDiagnostics ?? [] }.map { $0.jsonRepresentation() }
        Task { @MainActor [told] in crashes.forEach(told) }
    }
}
