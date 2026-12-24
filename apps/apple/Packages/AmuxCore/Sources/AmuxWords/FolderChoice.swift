import AmuxValues

extension FolderChoice {
    public var plainName: String { name.map(\.text).joined() }
}
