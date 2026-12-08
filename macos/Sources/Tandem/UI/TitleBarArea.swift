import AppKit
import SwiftUI

/// The empty part of the band at the top of a page, where a title bar would be. A page that puts its own row there (Messages: the
/// search and its buttons) takes the clicks of that band, so a double click there never reached macOS: the window could be made big
/// but not small again (Mark, 2026-12-08). Behind such a row this does what a title bar does: drag the window, and on a double click
/// what is chosen in System Settings (fill, minimize or nothing).
struct TitleBarArea: NSViewRepresentable {
    func makeNSView(context: Context) -> TitleBarView { TitleBarView() }
    func updateNSView(_ nsView: TitleBarView, context: Context) {}
}

final class TitleBarView: NSView {
    override func mouseDown(with event: NSEvent) {
        guard let window else { return }
        if event.clickCount == 2 {
            WindowFill.doubleClicked(window)
        } else {
            window.performDrag(with: event)
        }
    }
}

@MainActor
enum WindowFill {
    /// The frame from before the window filled the screen, per window.
    private static var before: [ObjectIdentifier: NSRect] = [:]

    static func doubleClicked(_ window: NSWindow) {
        let defaults = UserDefaults.standard
        if defaults.bool(forKey: "AppleMiniaturizeOnDoubleClick") { return window.miniaturize(nil) }
        switch defaults.string(forKey: "AppleActionOnDoubleClick") {
        case "Minimize": window.miniaturize(nil)
        case "None": break
        default: toggle(window)
        }
    }

    /// Fills the screen, or goes back to the size from before. A window that macOS filled itself has no size from before here: it goes
    /// back to most of the screen, in the middle.
    static func toggle(_ window: NSWindow) {
        guard let screen = window.screen ?? NSScreen.main else { return }
        let visible = screen.visibleFrame
        let key = ObjectIdentifier(window)
        if filled(window.frame, visible) {
            let back = before.removeValue(forKey: key) ?? visible.insetBy(dx: visible.width * 0.12, dy: visible.height * 0.1)
            window.setFrame(back, display: true, animate: true)
        } else {
            before[key] = window.frame
            window.setFrame(visible, display: true, animate: true)
        }
    }

    private static func filled(_ frame: NSRect, _ visible: NSRect) -> Bool {
        abs(frame.minX - visible.minX) < 8 && abs(frame.maxX - visible.maxX) < 8
            && abs(frame.minY - visible.minY) < 8 && abs(frame.maxY - visible.maxY) < 8
    }
}
