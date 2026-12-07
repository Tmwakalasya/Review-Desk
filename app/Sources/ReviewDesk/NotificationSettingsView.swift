import SwiftUI
import UserNotifications

struct NotificationSettingsView: View {
    @Environment(ReviewNotifications.self) private var notifications

    var body: some View {
        @Bindable var notifications = notifications
        Form {
            Section {
                Toggle("Notify me when a review is ready", isOn: Binding(
                    get: { notifications.enabled }, set: notifications.setEnabled))
                    .disabled(notifications.requestingPermission)
                Text("New submissions and revisions include the agent, project, and review title. Click a notification to open the review.")
                    .font(.callout).foregroundStyle(.secondary)
                if notifications.requestingPermission {
                    ProgressView("Waiting for notification permission…").controlSize(.small)
                }
                if notifications.authorization == .denied {
                    Text("macOS notifications are disabled for Review Desk. Enable them in System Settings → Notifications.")
                        .foregroundStyle(Theme.amber)
                    Button("Open System Settings") {
                        NSWorkspace.shared.open(URL(fileURLWithPath: "/System/Applications/System Settings.app"))
                    }
                }
                if let error = notifications.error {
                    Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(Theme.red)
                }
            } header: { Text("Notifications") }
            Section {
                Toggle("Show waiting reviews on the Dock icon", isOn: $notifications.showBadge)
                Text("The badge counts reviews that need your decision. Approving or requesting changes reduces the count; opening a review does not.")
                    .font(.callout).foregroundStyle(.secondary)
            } header: { Text("Dock badge") }
            Section {
                Text("Review Desk keeps checking for submissions when you close its window. Click its Dock icon to return. Choosing Quit (⌘Q) stops notifications until you open the app again.")
                    .font(.callout).foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .tint(Theme.accent)
        .frame(width: 510, height: 430)
        .onAppear { notifications.refreshAuthorization() }
    }
}
