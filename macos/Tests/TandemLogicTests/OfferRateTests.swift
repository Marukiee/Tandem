import Foundation
import Testing
import TandemLogic

@Suite struct OfferRateTests {
    @Test func oneOfferPerDeviceInTheWindow() {
        var rate = OfferRate(window: 5)
        let start = Date(timeIntervalSince1970: 1000)
        let r1 = rate.take(device: "a", at: start)
        #expect(r1)
        let r2 = rate.take(device: "a", at: start.addingTimeInterval(0.3))
        #expect(!r2)
        let r3 = rate.take(device: "a", at: start.addingTimeInterval(4.9))
        #expect(!r3)
        let r4 = rate.take(device: "b", at: start.addingTimeInterval(1))
        #expect(r4)
        let r5 = rate.take(device: "a", at: start.addingTimeInterval(5.1))
        #expect(r5)
    }
}
