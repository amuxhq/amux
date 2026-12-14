import AmuxValues

/// The list of what a review changed, in the page's order: each folder over
/// its files, and each file over the definitions its change touches.
public enum ReviewMap {
    public enum Item: Equatable {
        case folder(String)
        /// `open` with its definitions listed under it; nil when it has none.
        case file(ReviewFileHead, open: Bool?)
        case definition(path: String, ReviewOutlineEntry)
    }

    /// `opens` says which files list their definitions.
    public static func items(_ files: [ReviewFileHead], opens: (ReviewFileHead) -> Bool) -> [Item] {
        var items: [Item] = []
        var folder = ""
        for file in files {
            let cut = file.path.lastIndex(of: "/")
            let here = cut.map { String(file.path[..<$0]) } ?? ""
            if here != folder {
                folder = here
                if !here.isEmpty { items.append(.folder(here)) }
            }
            let open = file.outline.isEmpty ? nil : opens(file)
            items.append(.file(file, open: open))
            if open == true { items += file.outline.map { .definition(path: file.path, $0) } }
        }
        return items
    }
}
