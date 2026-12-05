import SwiftUI
import TandemCore

/// The first row of a device's own settings: whether it is active. Off, nothing goes to or from it on any device of the circle until one
/// of them sets it active again; it can still be rung (see `InactiveLinks`). It asks nothing, as setting it back is just as easy.
struct ActiveRow: View {
    @Environment(EngineModel.self) private var model
    let device: TandemDevice

    var body: some View {
        SettingRow(
            symbol: "power",
            title: "Active",
            subtitle: device.inactive ? "Inactive on all your devices. Ringing it still works." : "When not active, nothing goes to or from it on any of your devices"
        ) {
            Toggle("", isOn: Binding(get: { !device.inactive }, set: { model.setInactive(device.id, !$0) }))
                .controlSize(.mini)
        }
        .animation(.tandemFade, value: device.inactive)
    }
}

/// The same switch for this Mac, under its name in Settings. While this Mac is inactive this is the way back, and the only place that
/// says so: no banner, no warning that stays.
struct ThisMacActiveSection: View {
    @Environment(EngineModel.self) private var model

    var body: some View {
        let links = InactiveLinks.shared
        let active = !(links.thisMacAsked ?? links.thisMac)
        // While it is on the line says what turning it off does, as on the page of another device.
        let subtitle: LocalizedStringKey = active
            ? "When not active, nothing goes to or from it on any of your devices"
            : "Inactive on all your devices. Nothing goes to or from the others."
        Section {
            DescribedToggle("This device is active", subtitle: subtitle, isOn: Binding(get: { active }, set: { model.setInactive(model.myId, !$0) }))
                .disabled(!model.ready)
        }
    }
}
