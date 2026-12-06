import AppKit
import TandemCore

/// Files that another computer dropped on the edge of its screen, to this one. The computer shares its pointer with this Mac, so it is
/// the person who put them here, at that moment: they are taken without asking and put where the drop was, which is the folder of the
/// window of Finder in front, or else the Desktop.
@MainActor
final class DragLanding {
    static let shared = DragLanding()

    private struct Offer {
        var device: String
        var expected: Int
        var done = 0
    }

    private var offers: [UInt64: Offer] = [:]

    /// An offer arrived with the drag origin. Taken only from a computer that shares its pointer with this one. `count` is how many files
    /// it has, so a drag that is still held can wait for all of them.
    func take(offer: UInt64, from device: String, count: Int) -> Bool {
        guard PointerShare.shared.isPeer(device), let engine = EngineModel.shared.tandem else { return false }
        offers[offer] = Offer(device: device, expected: count)
        if offers.count > 40 { offers.removeValue(forKey: offers.keys.min() ?? offer) }
        do {
            try engine.acceptOffer(from: device, offer: offer)
            return true
        } catch {
            offers.removeValue(forKey: offer)
            return false
        }
    }

    /// A file of such an offer is in. True when it was one of ours and was dealt with here.
    func finished(offer: UInt64, from device: String, name: String, location: String?, error: String?) -> Bool {
        guard offers[offer]?.device == device else { return false }
        offers[offer]?.done += 1
        let from = EngineModel.shared.device(device)?.name ?? "?"
        guard error == nil, let location else {
            DragCarrier.shared.failed(from: device, arrived: offers[offer]?.done ?? 0)
            EngineModel.shared.showToast(String(localized: "A file from \(from) did not come in"))
            return true
        }
        // It hangs under the pointer first, to be put down with a press where the person wants it (see `DragCarrier`).
        if DragCarrier.shared.carry(URL(fileURLWithPath: location), name: name, from: device, arrived: offers[offer]?.done ?? 1, expected: offers[offer]?.expected) { return true }
        land(URL(fileURLWithPath: location), name: name, from: device)
        return true
    }

    /// Where files that came by a drag wait until they are put down (`DRAG_DIR` of the core). The core sweeps it after a day.
    nonisolated static var waitingFolder: URL { EngineModel.supportDirectory().appendingPathComponent("drag") }

    /// A file that is still in the waiting folder is moved to the downloads, with a name that is free there, and its new place is
    /// given. Anything else stays where it is.
    nonisolated static func rescue(_ path: String) -> String {
        guard path.hasPrefix(waitingFolder.path + "/") else { return path }
        return place(URL(fileURLWithPath: path), in: DownloadFolder.url).path
    }

    /// Puts a file that came by a drag where a drop on the edge goes, and shows it in Finder.
    func land(_ file: URL, name: String, from device: String) {
        let from = EngineModel.shared.device(device)?.name ?? "?"
        let location = file.path
        // Asking Finder which folder is in front can take a moment (or a question on the first time), so it is not done on the main thread.
        let finderInFront = NSWorkspace.shared.frontmostApplication?.bundleIdentifier == "com.apple.finder"
        Task { @MainActor in
            let folder = await Task.detached(priority: .userInitiated) { Self.dropFolder(finderInFront: finderInFront) }.value
            let placed = Self.place(URL(fileURLWithPath: location), in: folder)
            EngineModel.shared.showToast(String(localized: "\(name) from \(from) is in \(placed.deletingLastPathComponent().lastPathComponent)"))
            // Said where it is: the file is shown in Finder, so it is easy to find.
            NSWorkspace.shared.activateFileViewerSelecting([placed])
            // Allowed before Tandem asked ahead: the question comes now, after the drop, so the next one goes to the window in front.
            if finderInFront { FinderFolder.askAhead() }
        }
    }

    /// Moves the file to the folder where it was dropped, with a name that is free there.
    nonisolated static func place(_ source: URL, in folder: URL) -> URL {
        let manager = FileManager.default
        // Dropped on the folder it was received into: it is there already, and a free name would only rename it after itself.
        if source.deletingLastPathComponent().resolvingSymlinksInPath().path == folder.resolvingSymlinksInPath().path { return source }
        var target = folder.appendingPathComponent(source.lastPathComponent)
        var n = 2
        while manager.fileExists(atPath: target.path) {
            let base = source.deletingPathExtension().lastPathComponent
            let ext = source.pathExtension
            target = folder.appendingPathComponent(ext.isEmpty ? "\(base) \(n)" : "\(base) \(n).\(ext)")
            n += 1
        }
        do {
            try manager.moveItem(at: source, to: target)
            Quarantine.mark(target)
            return target
        } catch {
            return source
        }
    }

    /// The folder of the window of Finder that is in front, when Finder is the app in front and has a window that shows a folder, or else
    /// the Desktop. With another app in front the files do not go into a window of Finder somewhere behind it.
    nonisolated private static func dropFolder(finderInFront: Bool) -> URL {
        let desktop = FileManager.default.urls(for: .desktopDirectory, in: .userDomainMask).first ?? FileManager.default.homeDirectoryForCurrentUser
        guard finderInFront else { return desktop }
        return FinderFolder.front() ?? desktop
    }
}
