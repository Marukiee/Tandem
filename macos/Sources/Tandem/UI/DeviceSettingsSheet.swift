import ApplicationServices
import SwiftUI
import TandemCore

/// The settings of one device that are not on its page: its name, for every device of the circle, and what it may do on this Mac.
/// What is used often (the clipboard, its notifications, files without asking, where it stands) stays on the page itself.
struct DeviceSettingsSheet: View {
    @Environment(EngineModel.self) private var model
    let device: TandemDevice
    let close: () -> Void

    @Bindable private var share = PointerShare.shared
    @State private var trusted = AXIsProcessTrusted()
    @State private var name = ""
    @State private var finding = false
    @AppStorage(SideWatch.enabledKey) private var checkByItself = true
    @AppStorage(SideFinder.soundKey) private var sideSound = "quiet"
    @State private var denied: Set<TandemPermission> = []
    @State private var confirmRemoval = false

    /// What a device may do on a Mac, in the order it is asked. Messages and calls are what a phone gives, not a Mac, and files
    /// without asking and the clipboard are on the page of the device.
    private static let shown: [(TandemPermission, String, LocalizedStringKey, LocalizedStringKey)] = [
        (.browseFiles, "folder", "Browse files on this Mac", "See and fetch what is in the folders you share"),
        (.deleteFiles, "trash", "Delete files on this Mac", "Remove files from the folders you share"),
        (.seeNotifications, "bell", "See this Mac's notifications", "Notifications from this Mac show up there"),
        (.control, "cursorarrow.rays", "Control this Mac", "The mouse, the keyboard and the screen"),
        (.lock, "lock", "Lock this Mac", "From its own screen or a button"),
        (.unlock, "lock.open", "Unlock this Mac", "Without typing the password here"),
        (.restart, "arrow.clockwise", "Restart this Mac", "When it asks, after a confirmation"),
        (.wifiPassword, "wifi", "Get the Wi-Fi password", "When it has no network and asks for this one"),
    ]

    private var canRename: Bool { model.canRename(device.id) }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                DeviceGlyph(platform: device.platform, online: device.online, size: 40, deviceID: device.id)
                VStack(alignment: .leading, spacing: 1) {
                    Text(device.name).font(.title3.weight(.semibold)).lineLimit(1)
                    Text("Settings for this device").font(.callout).foregroundStyle(.secondary)
                }
                Spacer()
                RoundIconButton(symbol: "xmark", size: 28, action: close)
                    .keyboardShortcut(.cancelAction)
                    .help("Close")
            }
            .padding(20)

            Form {
                Section {
                    TextField("Name", text: $name)
                        .disabled(!canRename)
                        .onSubmit(save)
                } header: {
                    Text("Name")
                } footer: {
                    if canRename {
                        Text("Every device in your circle shows this name.")
                    } else {
                        Text("Update Tandem on \(device.name) to name it from here.")
                    }
                }

                if device.isComputer || device.platform == .android {
                    Section {
                        if device.caps.contains("side.listen") {
                            LabeledContent {
                                Button(finding ? "Listening…" : "Find by sound") {
                                    finding = true
                                    Task {
                                        let found = await SideFinder.find(device)
                                        finding = false
                                        model.showToast(SideFinder.message(found, name: device.name))
                                    }
                                }
                                .disabled(!device.online || finding)
                            } label: {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text("Find the side by sound")
                                    Text("This Mac plays a short sound left and right, and \(device.name) listens.").font(.caption).foregroundStyle(.secondary)
                                }
                            }
                        }
                        DescribedToggle(
                            "Check the side by itself",
                            subtitle: "When a second screen or the shared mouse starts, and every few minutes. With a sound too high to hear.",
                            isOn: $checkByItself
                        )
                        Picker("Sound for finding the side", selection: $sideSound) {
                            Text("Quiet (recommended)").tag("quiet")
                            Text("Audible").tag("audible")
                        }
                    } header: {
                        Text("Where it stands")
                    } footer: {
                        Text("Left or right is chosen on its page. Checking by itself and the sound count for every device.")
                    }
                }

                if device.isComputer {
                    Section {
                        DescribedToggle(
                            "May use this Mac",
                            subtitle: !trusted ? "Needs Accessibility, in Mouse and keyboard in Settings"
                                : share.controlledBy == device.id ? "Using this Mac right now" : "Its mouse and keyboard can cross over to this Mac",
                            isOn: Binding(
                                get: { share.isAllowed(device.id) && trusted },
                                set: { on in
                                    if on { share.allowed.insert(device.id) } else { share.allowed.remove(device.id) }
                                }
                            )
                        )
                        .disabled(!trusted)
                    } header: {
                        Text("Mouse and keyboard")
                    } footer: {
                        Text("Its mouse and keyboard cross over on the side chosen on its page.")
                    }
                }

                Section {
                    ForEach(Self.shown, id: \.0) { permission, symbol, title, subtitle in
                        Toggle(isOn: Binding(
                            get: { !denied.contains(permission) },
                            set: { allowed in
                                if allowed { denied.remove(permission) } else { denied.insert(permission) }
                                model.setPermission(permission, allowed: allowed, for: device.id)
                            }
                        )) {
                            Label {
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(title)
                                    Text(subtitle).font(.caption).foregroundStyle(.secondary)
                                }
                            } icon: {
                                Image(systemName: symbol).foregroundStyle(Palette.indigo)
                            }
                        }
                    }
                } header: {
                    Text("What \(device.name) may do on this Mac")
                }

                // Last, below everything that is used: it is done once, if ever (moved here from its page, Mark, 2026-12-05).
                Section {
                    LabeledContent {
                        Button("Remove", role: .destructive) { confirmRemoval = true }
                    } label: {
                        Label {
                            VStack(alignment: .leading, spacing: 1) {
                                Text("Remove this device")
                                Text(device.vouchedByRemoved ? "It was added by a device that has since been removed" : "It leaves the circle everywhere")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        } icon: {
                            Image(systemName: "trash").foregroundStyle(Palette.urgent)
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .scrollContentBackground(.hidden)
        }
        .frame(width: 520, height: 560)
        .confirmationDialog("Remove \(device.name)?", isPresented: $confirmRemoval, titleVisibility: .visible) {
            Button("Remove for good", role: .destructive) {
                close()
                model.remove(device.id)
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("It leaves the circle on every device and cannot come back without a new pairing.")
        }
        .onAppear {
            name = device.name
            denied = Set(model.deniedPermissions(device.id))
        }
        // However it is closed, with the cross, Escape or a click beside it, a changed name is kept.
        .onDisappear(perform: save)
    }

    private func save() {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canRename, !trimmed.isEmpty, trimmed != device.name else { return }
        model.renameDevice(device.id, to: trimmed)
    }
}

/// Which device has its settings open over the window, if any. Kept apart from the page, so the window can lay them over all of
/// itself, the sidebar included, with the rest dimmed and no longer reacting to the pointer.
@Observable final class DeviceSettingsShown {
    static let shared = DeviceSettingsShown()
    var id: String?
}

/// The settings of a device over the window, as the pairing panel is: the window dimmed behind it, and a click beside it closes it.
struct DeviceSettingsOverlay: View {
    let device: TandemDevice
    let close: () -> Void

    var body: some View {
        ZStack {
            Color.black.opacity(0.32)
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture(perform: close)
            DeviceSettingsSheet(device: device, close: close)
                .floatingGlass(in: .rect(cornerRadius: Metrics.panel, style: .continuous))
                .shadow(color: .black.opacity(0.28), radius: 30, y: 12)
                .transition(.scale(scale: 0.94).combined(with: .opacity))
        }
        .environment(\.hoverEnabled, true)
    }
}
