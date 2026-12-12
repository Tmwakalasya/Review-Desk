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
                        if model.isTutorial {
                            ReviewRow(review: review).tag(review.id)
                        } else {
                            ReviewRow(review: review)
                                .tag(review.id)
                                .contextMenu {
                                    Button("Delete Review…", role: .destructive) {
                                        model.requestDeleteReview(review.id)
                                    }
                                }
                        }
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
                        Label("Settings…", systemImage: "gearshape")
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
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(meta)
                        .font(.system(size: 11.5))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    if review.evidenceCritical > 0 {
                        Text("\(review.evidenceCritical) crit")
                            .font(.system(size: 10, weight: .semibold).monospacedDigit())
                            .foregroundStyle(Theme.red)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(Capsule().fill(Theme.redSoft))
                    } else if review.evidenceWarning > 0 {
                        Text("\(review.evidenceWarning) warn")
                            .font(.system(size: 10, weight: .medium).monospacedDigit())
                            .foregroundStyle(Theme.amber)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(Capsule().fill(Theme.amberSoft))
                    } else if review.evidenceIncomplete {
                        Image(systemName: "shield.slash")
                            .font(.system(size: 10))
                            .foregroundStyle(Theme.tertiary)
                            .help("Evidence scan incomplete or offline")
                    }
                    if review.addedLines > 0 || review.removedLines > 0 {
                        Spacer(minLength: 4)
                        HStack(spacing: 4) {
                            Text("+\(review.addedLines)")
                                .foregroundStyle(review.addedLines == 0 ? Theme.tertiary : Theme.green)
                            Text("−\(review.removedLines)")
                                .foregroundStyle(review.removedLines == 0 ? Theme.tertiary : Theme.red)
                        }
                        .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                        .fixedSize()
                    }
                }
                if review.files > 0 && review.status == .needsReview && review.viewedFiles > 0 {
                    let viewed = min(review.viewedFiles, review.files)
                    let fraction = Double(viewed) / Double(review.files)
                    HStack(spacing: 6) {
                        GeometryReader { bar in
                            ZStack(alignment: .leading) {
                                Capsule().fill(Theme.rule)
                                Capsule()
                                    .fill(viewed == review.files ? Theme.green : Theme.accent)
                                    .frame(width: max(4, bar.size.width * fraction))
                            }
                        }
                        .frame(height: 3)
                        Text("\(viewed)/\(review.files) viewed")
                            .font(.system(size: 10.5).monospacedDigit())
                            .foregroundStyle(viewed == review.files ? Theme.green : Theme.tertiary)
                            .fixedSize()
                    }
                    .padding(.top, 2)
                }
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
