import SwiftUI

/// The card that shows up at the top of the window and in the menu bar panel when a newer version is out. One card for the whole update: Later and
/// Update share its width, and Update turns into a progress bar while the file comes in. When it is in, the update installs and Tandem
/// starts again by itself, there is no second click. "Later" is remembered per version so it does not nag, and a failed update says so.
struct UpdateBanner: View {
    @LocalState private var updater = Updater.shared
    @AppStorage("updateDismissedVersion") private var dismissedVersion = ""
    /// Slides in from the bottom, for a banner that sits at the foot of something.
    var fromBottom = false
    /// Wide and floating, at the top of the window over the page (Mark found it ugly at the foot of the sidebar, 2026-12-05): the words
    /// on the left, Later and Update on the right. The menu bar panel keeps the narrow card, which fits its column.
    var wide = false

    private enum Phase { case rest, downloading, installing }

    /// What the card shows: one card whose parts change, not one view per state, so the change can be a movement.
    private var current: (release: Updater.Release, phase: Phase, progress: Double)? {
        switch updater.state {
        case let .available(release) where release.version != dismissedVersion: (release, .rest, 0)
        case let .downloading(release, progress): (release, .downloading, progress)
        case .installing:
            if let release = updater.installingRelease { (release, .installing, 1) } else { nil }
        default: nil
        }
    }

    /// Which card shows, as a number: the place around the card animates on it, so the room for the card opens in the same movement as
    /// the card comes in. With the room there at once and the card flying into it afterwards the two did not go together (2026-11-25).
    @MainActor static func stage(dismissed: String) -> Int {
        let updater = Updater.shared
        switch updater.state {
        case let .available(release): return release.version != dismissed ? 1 : 0
        case .downloading: return 2
        case .installing: return updater.installingRelease != nil ? 3 : 0
        case .failed: return updater.installFailed ? 4 : 0
        default: return 0
        }
    }

    var body: some View {
        Group {
            if let current {
                if wide { floating(wideCard(current.release, current.phase, current.progress)) }
                else { card(current.release, current.phase, current.progress) }
            } else if case let .failed(message) = updater.state, updater.installFailed {
                if wide { floating(failed(message)) } else { failed(message) }
            }
        }
        // It grows into its room as that opens, the text and the card together, instead of sliding in over what is under it.
        .transition(.opacity.combined(with: .scale(scale: 0.94, anchor: fromBottom ? .bottom : .top)))
        .animation(.tandemSpringy, value: updater.state)
    }

    // MARK: The wide card

    /// The look of the cards that float over the screen (`FloatingCard`): glass on a layer of the colour of a window, with a shadow.
    private func floating(_ content: some View) -> some View {
        let shape = RoundedRectangle(cornerRadius: Metrics.panel, style: .continuous)
        return content
            .frame(maxWidth: 640)
            .background(shape.fill(Color(nsColor: .windowBackgroundColor).opacity(0.62)))
            .floatingGlass(in: shape)
            .shadow(color: .black.opacity(0.18), radius: 18, y: 8)
    }

    private func wideCard(_ release: Updater.Release, _ phase: Phase, _ progress: Double) -> some View {
        let notes = Updater.notes(release.notes)
        return HStack(alignment: .center, spacing: 14) {
            // The icon of the app, as Mac apps show when they offer an update.
            Image(nsImage: NSApp.applicationIconImage)
                .resizable()
                .interpolation(.high)
                .frame(width: 44, height: 44)
            VStack(alignment: .leading, spacing: 2) {
                lines(release, phase, progress)
                if phase != .installing, !notes.isEmpty {
                    Text(notes.prefix(2).joined(separator: " \u{00B7} "))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .transition(.opacity)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            actions(release, phase, progress)
                .frame(width: 250)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .animation(.tandem, value: phase)
    }

    // MARK: The card

    private func card(_ release: Updater.Release, _ phase: Phase, _ progress: Double) -> some View {
        let notes = Updater.notes(release.notes)
        // No icon at the side: the room goes to the text (a sparkle there looked odd, 2026-11-25).
        return VStack(alignment: .leading, spacing: 6) {
            lines(release, phase, progress)
            if phase != .installing, !notes.isEmpty {
                VStack(alignment: .leading, spacing: 1) {
                    ForEach(notes, id: \.self) { note in
                        Text("\u{2022} \(note)").lineLimit(2).fixedSize(horizontal: false, vertical: true)
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
            actions(release, phase, progress)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(4)
        .background(Color.primary.opacity(0.05), in: .rect(cornerRadius: 22, style: .continuous))
        .animation(.tandem, value: phase)
    }

    /// Title and the line under it: the old pair fades out and the new one fades in on the same place, nothing slides.
    private func lines(_ release: Updater.Release, _ phase: Phase, _ progress: Double) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(phase == .installing ? "Installing \(release.version)" : "New version \(release.version)")
                .font(.callout.weight(.semibold)).lineLimit(1)
            Group {
                switch phase {
                case .rest: Text("You have \(updater.currentVersion)")
                case .downloading:
                    if release.size > 0 {
                        Text("\(Self.megabytes(Int64(Double(release.size) * progress))) of \(Self.megabytes(release.size)) MB").monospacedDigit().contentTransition(.numericText())
                    } else {
                        Text("Downloading")
                    }
                case .installing: Text("Restarts in a moment")
                }
            }
            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
        }
        .id(phase)
        .transition(.opacity)
        .frame(maxWidth: .infinity, alignment: .leading)
        .frame(height: 38)
    }

    // MARK: Buttons and bar

    /// Later takes a third of the width and Update two thirds. While the file comes in Later shrinks to nothing and Update is the bar.
    /// The wide card at the top of the window has room for buttons of a normal size: the small ones of the menu bar panel looked thin
    /// there (Mark, 2026-12-05).
    private var buttonHeight: CGFloat { wide ? 36 : 28 }
    private var buttonFont: Font { wide ? .callout.weight(.semibold) : .caption.weight(.semibold) }

    private func actions(_ release: Updater.Release, _ phase: Phase, _ progress: Double) -> some View {
        GeometryReader { proxy in
            let share: CGFloat = phase == .rest ? 1 : 0
            let gap = 8 * share
            let later = (proxy.size.width - 8) / 3 * share
            let updateWidth = proxy.size.width - later - gap
            HStack(spacing: 0) {
                Button { dismissedVersion = release.version } label: {
                    Text("Later").font(buttonFont).lineLimit(1).fixedSize().frame(maxWidth: .infinity)
                }
                .buttonStyle(.tandemGlass)
                .controlSize(wide ? .large : .small)
                .frame(width: later)
                .clipped()
                .opacity(share)
                .allowsHitTesting(phase == .rest)
                Spacer().frame(width: gap)
                ZStack {
                    Button { Task { await updater.install() } } label: {
                        Text("Update").font(buttonFont).lineLimit(1).frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.tandemGlassProminent)
                    .controlSize(wide ? .large : .small)
                    .opacity(phase == .rest ? 1 : 0)
                    .allowsHitTesting(phase == .rest)
                    .help("Update and restart")
                    bar(phase, progress, width: updateWidth)
                        .opacity(phase == .rest ? 0 : 1)
                        .allowsHitTesting(false)
                }
                .frame(width: updateWidth)
            }
        }
        .frame(height: buttonHeight)
    }

    /// The bar that Update turns into: filled as far as the download has come, full and softly shimmering while it installs.
    private func bar(_ phase: Phase, _ progress: Double, width: CGFloat) -> some View {
        ZStack(alignment: .leading) {
            Capsule().fill(Color.primary.opacity(0.1))
            Capsule().fill(Palette.indigo.gradient)
                .frame(width: max(0, width * (phase == .installing ? 1 : progress)))
                .animation(.tandem, value: progress)
            if phase == .installing { Sheen().clipShape(.capsule) }
            ZStack {
                if phase == .installing {
                    Text("Installing…").transition(.opacity)
                } else {
                    Text("\(Int((progress * 100).rounded()))%").monospacedDigit().contentTransition(.numericText())
                        .transition(.opacity)
                }
            }
            .font(wide ? .callout.weight(.bold) : .caption.weight(.bold))
            .foregroundStyle(phase == .installing || progress > 0.5 ? Color.white : Color.primary)
            .frame(maxWidth: .infinity)
        }
        .frame(height: buttonHeight)
        .animation(.tandem, value: phase)
    }

    /// A soft light that passes over the full bar while the installer works.
    private struct Sheen: View {
        var body: some View {
            TimelineView(.animation) { context in
                GeometryReader { proxy in
                    let t = context.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 1.4) / 1.4
                    LinearGradient(colors: [.clear, .white.opacity(0.22), .clear], startPoint: .leading, endPoint: .trailing)
                        .frame(width: proxy.size.width * 0.6)
                        .offset(x: proxy.size.width * (CGFloat(t) * 1.6 - 0.6))
                }
            }
        }
    }

    // MARK: Failed

    private func failed(_ message: String) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center, spacing: 10) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(Palette.urgent)
                    .frame(width: 40, height: 40)
                    .background(Palette.urgent.opacity(0.16), in: .rect(cornerRadius: 13, style: .continuous))
                VStack(alignment: .leading, spacing: 1) {
                    Text("The update did not work").font(.callout.weight(.semibold)).lineLimit(1)
                    Text(message).font(.caption).foregroundStyle(.secondary).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 4)
                RowActionButton(symbol: "xmark", help: "Dismiss") { updater.state = .idle }
            }
            Button {
                Task {
                    // The release is forgotten once it failed, so look again, then install what is there.
                    await updater.check(manual: true)
                    await updater.install()
                }
            } label: {
                Text("Again").font(.caption.weight(.semibold)).frame(maxWidth: .infinity)
            }
            .buttonStyle(.tandemGlassProminent)
            .controlSize(.small)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(4)
        .background(Palette.urgent.opacity(0.12), in: .rect(cornerRadius: 22, style: .continuous))
    }

    private static func megabytes(_ count: Int64) -> String {
        (Double(count) / 1_000_000).formatted(.number.precision(.fractionLength(1)))
    }
}
