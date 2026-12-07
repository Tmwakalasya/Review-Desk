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

/// First run: how work gets here.
struct NoReviewsView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Image(systemName: "tray")
                .font(.system(size: 26, weight: .light))
                .foregroundStyle(Theme.accent)
            VStack(alignment: .leading, spacing: 6) {
                Text("No reviews yet")
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(Theme.ink)
                Text("When a coding agent finishes a task, it submits the work here. You comment, then approve it or send it back, and the agent reads your feedback.")
                    .font(.system(size: 13))
                    .foregroundStyle(Theme.secondary)
                    .lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 8) {
                Eyebrow(text: "An agent submits with")
                Text("review-desk submit --title \"Keep drafts\" \\\n  --request \"Don't lose my draft\" \\\n  --summary \"What changed\"\nreview-desk feedback 1 --wait 600")
                    .font(Theme.code)
                    .foregroundStyle(Theme.ink)
                    .textSelection(.enabled)
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 6).fill(Theme.paper))
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Theme.rule))
            }
            HStack(spacing: 8) {
                Button("Copy agent instructions") { model.copyAgentGuide() }
                    .buttonStyle(.primary)
                Text("Paste them into CLAUDE.md or AGENTS.md.")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.secondary)
            }
        }
        .frame(maxWidth: 480)
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct ToastView: View {
    let toast: Toast

    var body: some View {
        Label(toast.message, systemImage: toast.kind == .error ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
            .font(.system(size: 12.5, weight: .medium))
            .foregroundStyle(toast.kind == .error ? Theme.red : Theme.ink)
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(Capsule().fill(toast.kind == .error ? Theme.redSoft : Theme.raised))
            .overlay(Capsule().strokeBorder(Theme.rule))
            .shadow(color: .black.opacity(0.1), radius: 10, y: 4)
            .padding(.bottom, 18)
            .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}
