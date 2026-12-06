import AppKit
import SwiftUI

/// AirPlay on the Mac. macOS has a receiver of its own since macOS 12, so Tandem brings none here: the row says where it is and
/// opens it. On the phone and on Linux and Windows the receiver is Tandem's own (docs/AIRPLAY.md).
struct AirPlaySettings: View {
    var body: some View {
        Section {
            LabeledContent {
                Button("Open") { Self.openSystemSettings() }
            } label: {
                VStack(alignment: .leading, spacing: 2) {
                    Text("AirPlay speaker")
                    Text("**System Settings › General › AirDrop & Handoff**. macOS has its own AirPlay Receiver.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    private static func openSystemSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.AirDrop-Handoff-Settings.extension") { NSWorkspace.shared.open(url) }
    }
}
