import Testing
import TandemLogic

struct InactiveRulesTests {
    private let circle: Set<String> = ["phone", "laptop", "pc"]

    @Test func aDeviceThatTurnsInactiveIsCutOffAndLeavesTheMouse() {
        let change = InactiveRules.change(from: InactiveState(), to: InactiveState(devices: ["phone"]), ids: circle)
        #expect(change == InactiveChange(cut: ["phone"], newlyInactive: ["phone"]))
    }

    @Test func thisMacInactiveCutsEveryLinkButMakesNoOtherDeviceInactive() {
        // The arrangement of the shared mouse stays: none of the others is inactive.
        let change = InactiveRules.change(from: InactiveState(), to: InactiveState(thisMac: true), ids: circle)
        #expect(change == InactiveChange(cut: circle))
    }

    @Test func backToActiveOpensTheLinkAgain() {
        let change = InactiveRules.change(from: InactiveState(devices: ["phone"]), to: InactiveState(), ids: circle)
        #expect(change == InactiveChange(opened: ["phone"]))
    }

    @Test func thisMacBackLeavesAnInactiveDeviceCutOff() {
        let change = InactiveRules.change(from: InactiveState(thisMac: true, devices: ["phone"]), to: InactiveState(devices: ["phone"]), ids: circle)
        #expect(change == InactiveChange(opened: ["laptop", "pc"]))
    }

    @Test func aDeviceThatTurnsInactiveWhileThisMacIsStillLeavesTheMouse() {
        // Its link was cut already, so nothing new stops; it still leaves the shared mouse for when this Mac is back.
        let change = InactiveRules.change(from: InactiveState(thisMac: true), to: InactiveState(thisMac: true, devices: ["pc"]), ids: circle)
        #expect(change == InactiveChange(newlyInactive: ["pc"]))
    }

    @Test func nothingChangedIsNoChange() {
        let state = InactiveState(devices: ["phone"])
        #expect(InactiveRules.change(from: state, to: state, ids: circle) == InactiveChange())
    }

    @Test func aDeviceNotInTheCircleIsLeftOut() {
        let change = InactiveRules.change(from: InactiveState(), to: InactiveState(devices: ["gone"]), ids: circle)
        #expect(change == InactiveChange())
    }
}
