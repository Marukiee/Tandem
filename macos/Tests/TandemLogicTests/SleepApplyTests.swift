import Testing
import TandemLogic

@Suite struct SleepApplyTests {
    @Test func onThenOffWhileTheFirstApplyRuns() {
        var state = SleepApply(applied: false)
        let r1 = state.wish(true)
        #expect(r1)
        #expect(state.target == true)
        // Off while the first apply is still running: no second one at the same time.
        let r2 = state.wish(false)
        #expect(!r2)
        #expect(state.mustRestoreAtQuit)
        // The first finishes: sleep is off now, so a second apply must switch it back.
        let r3 = state.finished(success: true)
        #expect(r3)
        #expect(state.target == false)
        let r4 = state.finished(success: true)
        #expect(!r4)
        #expect(state.applied == false)
        #expect(!state.running)
        #expect(!state.mustRestoreAtQuit)
    }

    @Test func nothingToDoWhenAlreadySo() {
        var state = SleepApply(applied: false)
        let r5 = state.wish(false)
        #expect(!r5)
        #expect(!state.running)
    }

    @Test func aFailedApplyIsNotRepeated() {
        var state = SleepApply(applied: false)
        let r6 = state.wish(true)
        #expect(r6)
        let r7 = state.finished(success: false)
        #expect(!r7)
        #expect(state.applied == false)
        #expect(!state.running)
    }

    @Test func aWishThatChangedDuringAFailureStartsAgain() {
        var state = SleepApply(applied: true)
        let r8 = state.wish(false)
        #expect(r8)
        let r9 = state.wish(true)
        #expect(!r9)
        // The switch back failed, and the wish is back to the old state: nothing to do.
        let r10 = state.finished(success: false)
        #expect(!r10)
        #expect(state.applied == true)
    }

    @Test func restoreAtQuitWhenStartedAsDisabled() {
        #expect(SleepApply(applied: true).mustRestoreAtQuit)
    }
}
