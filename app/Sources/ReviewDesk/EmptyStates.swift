import SwiftUI

struct Placeholder: View {
    let symbol: String
    let text: String

    var body: some View {
        VStack(spacing: 8) {
            Image(systemName: symbol)
                .font(.system(size: 22, weight: .light))
                .foregroundStyle(Theme.tertiary)
            Text(text)
                .font(.system(size: 12.5))
                .foregroundStyle(Theme.secondary)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Returning users can restart setup or practice without relaunching the app.
struct NoReviewsView: View {
    @Environment(OnboardingModel.self) private var onboarding
    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            Image(systemName: "tray").font(.system(size: 28, weight: .light)).foregroundStyle(Theme.accent)
            Text("Ready for your first review").font(Theme.ui(22, weight: .semibold)).tracking(-0.3).foregroundStyle(Theme.ink)
            Text("Set up a project so your coding agent can submit its work here. You’ll review the changes and send feedback from this window.")
                .font(Theme.ui(14)).lineSpacing(3).foregroundStyle(Theme.secondary)
            HStack(spacing: 12) {
                Button("Set up a project", action: onboarding.showSetup).buttonStyle(.primary)
                Button("Try a sample review", action: onboarding.startTutorial).buttonStyle(.secondary)
            }
        }.frame(maxWidth: 460).padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct ToastView: View {
    let toast: Toast

    var body: some View {
        Label(toast.message, systemImage: toast.kind == .error ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
            .font(.system(size: 12.5, weight: .medium))
            .foregroundStyle(toast.kind == .error ? Theme.red : Theme.ink)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(RoundedRectangle(cornerRadius: 6).fill(toast.kind == .error ? Theme.redSoft : Theme.raised))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule, lineWidth: 1))
            .shadow(color: .black.opacity(0.1), radius: 10, y: 4)
            .padding(.bottom, 18)
            .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}
