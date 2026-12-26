import SwiftUI

/// EternalMonitor4CSP fork: the PC's open windows, to move one onto this
/// screen (`WindowPicker`). Opened from the controls, fetched afresh each
/// time; it closes itself once the window is here.
struct WindowListSheet: View {
    @EnvironmentObject var connectionManager: ConnectionManager
    @Environment(\.dismiss) private var dismiss

    private var picker: WindowPicker { connectionManager.windowPicker }

    var body: some View {
        NavigationStack {
            content
                .navigationTitle(L("Windows on the PC"))
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button(L("Close")) { dismiss() }
                    }
                    ToolbarItem(placement: .primaryAction) {
                        Button { connectionManager.openWindowList() } label: {
                            Image(systemName: "arrow.clockwise")
                        }
                        .accessibilityLabel(L("Refresh"))
                        .disabled(picker.waiting)
                    }
                }
        }
        .onAppear { connectionManager.openWindowList() }
        .onDisappear { connectionManager.closeWindowList() }
        .onChange(of: picker.pick) { _, pick in
            if case .done(_, .moved) = pick { dismiss() }
        }
    }

    @ViewBuilder
    private var content: some View {
        switch picker.list {
        case .closed, .loading:
            ProgressView()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        case .unanswered:
            message(L("The PC did not send its windows."), retry: true)
        case .ready(let windows) where windows.isEmpty:
            message(L("No windows are open on the PC."), retry: true)
        case .ready(let windows):
            List {
                if let problem = problem {
                    Section {
                        Label(problem, systemImage: "exclamationmark.triangle")
                            .foregroundStyle(.orange)
                    }
                }
                // Dialogs come first, and only when off this screen (the PC
                // leaves out the rest): one open where it cannot be seen
                // keeps its app from going on.
                let dialogs = windows.filter { $0.flags & WindowEntry.dialogFlag != 0 }
                if !dialogs.isEmpty {
                    Section(L("Dialogs not on this screen")) {
                        ForEach(dialogs, id: \.index) { window in
                            row(window)
                        }
                    }
                }
                Section {
                    ForEach(windows.filter { $0.flags & WindowEntry.dialogFlag == 0 }, id: \.index) { window in
                        row(window)
                    }
                } footer: {
                    Text(L("The window you pick moves to this screen. After that, dialogs it opens on the PC come here too."))
                }
            }
        }
    }

    private func row(_ window: WindowEntry) -> some View {
        Button {
            connectionManager.moveWindow(window.index)
        } label: {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(window.title)
                        .lineLimit(2)
                        .foregroundStyle(.primary)
                    if !window.app.isEmpty {
                        Text(window.app)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer(minLength: 8)
                if picker.pick == .moving(index: window.index) {
                    ProgressView()
                } else if window.flags & WindowEntry.onScreenFlag != 0 {
                    Text(L("On this screen"))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else if window.flags & WindowEntry.minimizedFlag != 0 {
                    Text(L("Minimized"))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
        .disabled(picker.waiting)
    }

    /// Why the last pick did not move its window.
    private var problem: String? {
        switch picker.pick {
        case .none, .moving, .done(_, .moved):
            return nil
        case .unanswered:
            return L("The PC did not say whether the window moved.")
        case .done(_, .gone):
            return L("That window has closed. Refresh the list and try again.")
        case .done(_, .denied):
            return L("That app runs as administrator, so the PC app cannot move it.")
        case .done(_, .noScreen):
            return L("The PC is not showing anything on this screen right now.")
        case .done(_, .failed):
            return L("Windows did not move that window.")
        }
    }

    private func message(_ text: String, retry: Bool) -> some View {
        VStack(spacing: 16) {
            Text(text)
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
            if retry {
                Button(L("Try again")) { connectionManager.openWindowList() }
            }
        }
        .padding()
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

extension HostWindowOpener {
    /// Why the last ask to open the PC app's window here failed.
    var problem: String? {
        switch state {
        case .idle, .opening, .done(.moved):
            return nil
        case .unanswered:
            return L("The PC did not say whether its app's window opened.")
        case .done(.noScreen):
            return L("The PC is not showing anything on this screen right now.")
        case .done(.gone), .done(.denied), .done(.failed):
            return L("The PC could not show its app's window on this screen.")
        }
    }
}
