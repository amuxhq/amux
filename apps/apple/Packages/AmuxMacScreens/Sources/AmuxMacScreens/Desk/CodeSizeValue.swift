import AmuxWords
import SwiftUI

extension EnvironmentValues {
    /// The size code is set at in files, reviews and terminals, as the
    /// core keeps it for the window (`DeskFrame.code_size`).
    @Entry public var codeSize: Double = CodeSize.usual
}
