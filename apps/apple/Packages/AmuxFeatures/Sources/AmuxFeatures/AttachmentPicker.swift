import AmuxAppCore
import AmuxDesign
import AmuxMirror
import PhotosUI
import UIKit
import UniformTypeIdentifiers

/// The system's pickers of photos and of files, for a message.
@MainActor
final class AttachmentPicker: NSObject, PHPickerViewControllerDelegate, UIDocumentPickerDelegate {
    private let picked: PickedFiles
    private var attach: ([Picked]) -> Void = { _ in }

    init(_ picked: PickedFiles) { self.picked = picked }

    /// Asks over `presenter`, and hands over what the person picked, if they
    /// did.
    func ask(photos: Bool, over presenter: UIViewController, attach: @escaping ([Picked]) -> Void) {
        self.attach = attach
        let picker: UIViewController
        if photos {
            var asked = PHPickerConfiguration()
            asked.filter = .images
            asked.selectionLimit = 5
            let photos = PHPickerViewController(configuration: asked)
            photos.delegate = self
            picker = photos
        } else {
            let files = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
            files.allowsMultipleSelection = true
            files.delegate = self
            picker = files
        }
        presenter.present(picker, animated: !AmuxEnvironment.current.motionDisabled)
    }

    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: !AmuxEnvironment.current.motionDisabled)
        guard !results.isEmpty else { return }
        let attach = attach, picked = picked
        Task {
            var photos: [Picked] = []
            for (index, result) in results.enumerated() {
                let types = result.itemProvider.registeredTypeIdentifiers.compactMap { UTType($0) }
                let type = types.first { $0.conforms(to: .image) } ?? types.first ?? .image
                guard let data = await Self.data(of: result.itemProvider, as: type) else { continue }
                let photo = PickedAttachment.photo(data, types: types, index: index + 1)
                photos.append(picked.bytes(photo.data, name: photo.name, mime: photo.mime))
            }
            if !photos.isEmpty { attach(photos) }
        }
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        if !urls.isEmpty { attach(urls.map(file)) }
    }

    private func file(_ url: URL) -> Picked {
        // An iPhone's photos are of a kind that few others read.
        guard UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) == true,
              let data = try? Data(contentsOf: url)
        else { return picked.file(url) }
        let picture = PickedAttachment.file(data, name: url.lastPathComponent)
        return picked.bytes(picture.data, name: picture.name, mime: picture.mime)
    }

    private static func data(of provider: NSItemProvider, as type: UTType) async -> Data? {
        await withCheckedContinuation { done in
            provider.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in
                done.resume(returning: data)
            }
        }
    }
}
