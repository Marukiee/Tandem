import Testing
import TandemLogic

@Suite struct FolderPlannerTests {
    @Test func anOrdinaryTreeComesOutWhole() async throws {
        let tree: [String: [FolderPlanner.Entry]] = [
            "/Photos": [.init(name: "a.jpg", dir: false), .init(name: "Trip", dir: true)],
            "/Photos/Trip": [.init(name: "b.jpg", dir: false)],
        ]
        let items = try await FolderPlanner.plan(root: "/Photos") { tree[$0] ?? [] }
        #expect(items.map(\.remote) == ["/Photos/a.jpg", "/Photos/Trip", "/Photos/Trip/b.jpg"])
        #expect(items.last?.components == ["Trip", "b.jpg"])
        #expect(items[1].dir)
    }

    @Test func aTreeThatNeverEndsStops() async {
        await #expect(throws: FolderPlanner.Failure.tooDeep) {
            _ = try await FolderPlanner.plan(root: "/loop") { _ in [.init(name: "again", dir: true)] }
        }
    }

    @Test func aFolderWithTooManyItemsStops() async {
        await #expect(throws: FolderPlanner.Failure.tooMany) {
            _ = try await FolderPlanner.plan(root: "/big", maxItems: 100) { _ in
                (0..<60).map { .init(name: "f\($0)", dir: false) } + [.init(name: "sub", dir: true)]
            }
        }
    }

    @Test func theRootOfADeviceHasNoDoubleSlash() async throws {
        let items = try await FolderPlanner.plan(root: "/") { $0 == "/" ? [.init(name: "x", dir: false)] : [] }
        #expect(items.first?.remote == "/x")
    }
}
