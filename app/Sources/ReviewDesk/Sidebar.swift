import SwiftUI

/// The inbox: every review, grouped by who has to act next.
struct Sidebar: View {
    @Environment(AppModel.self) private var model

    private var groups: [(String, [ReviewSummary])] {
        let order: [(ReviewStatus, String)] = [
            (.needsReview, "Needs review"),
            (.changesRequested, "Waiting on agent"),
            (.approved, "Approved"),
            (.closed, "Closed"),
        ]
        return order.compactMap { status, title in
            let reviews = model.reviews.filter { $0.status == status }
            return reviews.isEmpty ? nil : (title, reviews)
        }
    }

    var body: some View {
        let selection = Binding(
            get: { model.selectedReviewID },
            set: { model.select(review: $0) })
        List(selection: selection) {
            ForEach(groups, id: \.0) { title, reviews in
                Section {
                    ForEach(reviews) { review in
                        ReviewRow(review: review).tag(review.id)
                    }
                } header: {
                    HStack {
                        Text(title)
                        Spacer()
                        Text("\(reviews.count)").monospacedDigit()
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .overlay {
            if model.loaded && model.reviews.isEmpty {
                Text("No reviews yet")
                    .font(.system(size: 12))
                    .foregroundStyle(Theme.tertiary)
            }
        }
        .safeAreaInset(edge: .bottom) {
            VStack(alignment: .leading, spacing: 2) {
                if !model.isTutorial {
                    SettingsLink {
                        Label("Notifications…", systemImage: "bell")
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }.buttonStyle(.quiet).padding(.horizontal, 10).padding(.top, 8)
                }
                Button {
                    model.copyAgentGuide()
                } label: {
                    Label("Copy agent instructions", systemImage: "doc.on.doc")
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.quiet)
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .help("Paste these into an agent's instructions so it submits work here.")
            }
        }
    }
}

struct ReviewRow: View {
    let review: ReviewSummary

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Circle()
                .fill(review.status.strong)
                .frame(width: 7, height: 7)
                .alignmentGuide(.firstTextBaseline) { $0[.bottom] - 1 }
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline) {
                    Text(review.title)
                        .font(.system(size: 13, weight: .medium))
                        .lineLimit(2)
                    Spacer(minLength: 6)
                    Text(ago(review.updatedAt))
                        .font(.system(size: 11).monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                Text(meta)
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
        .padding(.vertical, 3)
    }

    private var meta: String {
        var parts = [review.repoName]
        if let agent = review.agent { parts.append(agent) }
        parts.append(review.rounds > 1 ? "round \(review.rounds)" : review.files == 1 ? "1 file" : "\(review.files) files")
        return parts.joined(separator: " · ")
    }
}
