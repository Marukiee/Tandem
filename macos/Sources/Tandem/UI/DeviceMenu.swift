import AppKit
import SwiftUI
import TandemCore

/// What a right click on a device in the sidebar offers: the things that are done most, without opening its page (asked by Mark,
/// 2026-12-05). The same items in the same order as on Linux, Windows and a long press on Android. What it cannot do now is grey, as
/// on its page; ringing passes while it is inactive.
struct DeviceMenu: View {
    @Environment(EngineModel.self) private var model
    let device: TandemDevice
    /// The device whose removal waits for a yes, asked by whoever shows this menu.
    @Binding var removing: TandemDevice?

    var body: some View {
        let reachable = device.online
        Button("Send files…", systemImage: "paperplane") { pickFiles() }
            .disabled(!reachable)
        Button("Send clipboard", systemImage: "doc.on.clipboard") { model.sendClipboard(to: [device.id]) }
            .disabled(!(device.online || device.ble))
        let ringing = model.ringing.contains(device.id)
        Button(ringing ? "Stop sound" : "Play sound", systemImage: ringing ? "bell.slash" : "bell.and.waves.left.and.right") {
            model.ring(device.id, on: !ringing)
        }
        .disabled(!InactiveLinks.shared.canRing(device))
        if device.isComputer || device.caps.contains("pointer.in") {
            let cut = InactiveLinks.shared.cutOff(device.id)
            Toggle(isOn: Binding(
                get: { !cut && PointerShare.shared.mouseOn(for: device.id) },
                set: { PointerShare.shared.setMouse($0, for: device.id) }
            )) {
                Label("Universal mouse", systemImage: "computermouse")
            }
            .disabled(cut)
        }
        if device.caps.contains("screen.extend.view") {
            let extending = ScreenHost.shared.isExtending(to: device.id)
            Button(extending ? "Stop extending" : "Extend my screen", systemImage: "rectangle.on.rectangle") {
                if extending { ScreenHost.shared.stop(peer: device.id) }
                else if !VirtualDisplay.isAvailable { model.showToast(String(localized: "This Mac cannot make an extra screen")) }
                else { ScreenHost.shared.offerExtend(to: device) }
            }
            .disabled(!device.online && !extending)
        }
        if device.canShowScreen {
            Button(device.isComputer ? "Control computer" : "Show phone screen", systemImage: device.isComputer ? "display" : "iphone.gen3") {
                LiveManager.shared.start(device: device, kind: .screen)
            }
            .disabled(!device.online)
        }
        Divider()
        Toggle(isOn: Binding(get: { !device.inactive }, set: { model.setInactive(device.id, !$0) })) {
            Label("Active", systemImage: "power")
        }
        Button("Settings for this device…", systemImage: "gearshape") { DeviceSettingsShown.shared.id = device.id }
        Divider()
        Button("Remove this device…", systemImage: "trash", role: .destructive) { removing = device }
    }

    private func pickFiles() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = true
        panel.prompt = String(localized: "Send")
        panel.message = String(localized: "Choose files to send to \(device.name)")
        NSApp.activate(ignoringOtherApps: true)
        if panel.runModal() == .OK { model.send(urls: panel.urls, to: [device.id]) }
    }
}

extension View {
    /// The question before a device leaves the circle, for the device a menu chose.
    func removeDeviceDialog(_ removing: Binding<TandemDevice?>, model: EngineModel) -> some View {
        confirmationDialog(
            Text("Remove \(removing.wrappedValue?.name ?? "")?"),
            isPresented: Binding(get: { removing.wrappedValue != nil }, set: { if !$0 { removing.wrappedValue = nil } }),
            titleVisibility: .visible,
            presenting: removing.wrappedValue
        ) { device in
            Button("Remove for good", role: .destructive) { model.remove(device.id) }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("It leaves the circle on every device and cannot come back without a new pairing.")
        }
    }
}
