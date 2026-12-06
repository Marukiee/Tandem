import Foundation
import Testing
import TandemLogic

@Suite struct QuickShareRulesTests {
    @Test func webLinksPass() {
        #expect(QuickShareRules.openableLink("https://tandem.example/x?y=1") != nil)
        #expect(QuickShareRules.openableLink("http://example.com") != nil)
        #expect(QuickShareRules.openableLink("  HTTPS://example.com/a \n") != nil)
    }

    @Test func otherSchemesAndNonLinksDoNot() {
        for text in ["file:///Applications/Calculator.app", "smb://attacker/share", "tandem://pair", "javascript:alert(1)",
                     "vnc://host", "ssh://host", "just some text", "", "https://", "example.com"] {
            #expect(QuickShareRules.openableLink(text) == nil, "\(text)")
        }
    }
}
