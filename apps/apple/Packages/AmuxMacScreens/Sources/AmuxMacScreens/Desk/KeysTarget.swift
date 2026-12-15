import AmuxAppCore
import AmuxMirror
import SwiftUI

extension EnvironmentValues {
    /// Where the core wants the keys, and where the window has them.
    @Entry public var keys: FocusFollower<KeysTarget>? = nil
}

extension View {
    /// Something that can hold the keys and that the core can name: it
    /// takes them when the core asks, once it is on screen, and says when
    /// it has them and when it no longer does.
    public func keysTarget(_ target: KeysTarget, focused: FocusState<Bool>.Binding) -> some View {
        modifier(KeysHolder(target: target, focused: focused))
    }
}

private struct KeysHolder: ViewModifier {
    let target: KeysTarget
    var focused: FocusState<Bool>.Binding
    @Environment(\.keys) private var keys

    func body(content: Content) -> some View {
        content
            .onAppear {
                keys?.mount(target) {
                    focused.wrappedValue = true
                    return true
                }
            }
            .onDisappear { keys?.unmount(target) }
            .onChange(of: focused.wrappedValue) { _, now in
                if now { keys?.took(target) } else { keys?.lost(target) }
            }
    }
}
