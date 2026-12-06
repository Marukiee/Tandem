import Foundation

/// The walk over a folder of another device, before anything of it is downloaded. The other device decides what its listing says, so
/// the walk has limits: a tree that never ends (or loops) would otherwise fill the disk.
public enum FolderPlanner {
    public static let maxDepth = 32
    public static let maxItems = 50_000

    public struct Entry: Sendable, Equatable {
        public let name: String
        public let dir: Bool
        public init(name: String, dir: Bool) { self.name = name; self.dir = dir }
    }

    /// One thing to fetch: where it is on the other device, the names from the folder down to it, and whether it is a folder.
    public struct Item: Sendable, Equatable {
        public let remote: String
        public let components: [String]
        public let dir: Bool
    }

    public enum Failure: Error, Equatable { case tooDeep, tooMany }

    /// Everything under `root`, folders before what is in them.
    public static func plan(
        root: String, maxDepth: Int = FolderPlanner.maxDepth, maxItems: Int = FolderPlanner.maxItems,
        list: (String) async throws -> [Entry]
    ) async throws -> [Item] {
        var items: [Item] = []
        try await walk(remote: root, components: [], depth: 1, maxDepth: maxDepth, maxItems: maxItems, list: list, into: &items)
        return items
    }

    private static func walk(
        remote: String, components: [String], depth: Int, maxDepth: Int, maxItems: Int,
        list: (String) async throws -> [Entry], into items: inout [Item]
    ) async throws {
        guard depth <= maxDepth else { throw Failure.tooDeep }
        for entry in try await list(remote) {
            guard items.count < maxItems else { throw Failure.tooMany }
            let path = (remote == "/" ? "" : remote) + "/" + entry.name
            let names = components + [entry.name]
            items.append(Item(remote: path, components: names, dir: entry.dir))
            if entry.dir {
                try await walk(remote: path, components: names, depth: depth + 1, maxDepth: maxDepth, maxItems: maxItems, list: list, into: &items)
            }
        }
    }
}
