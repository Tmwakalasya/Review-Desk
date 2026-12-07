import AppKit
import Observation
import UserNotifications

/// Tracks submissions, not edits to comments or viewed-file flags. The first
/// successful inbox load is a quiet baseline; its waiting reviews still count.
struct ReviewActivity {
    private var rounds: [Int64: Int64]?
    private(set) var waitingIDs: Set<Int64> = []

    mutating func observe(_ reviews: [ReviewSummary]) -> [ReviewSummary] {
        let previous = rounds
        let waiting = Set(reviews.filter { $0.status == .needsReview }.map(\.id))
        waitingIDs = waiting
        rounds = Dictionary(uniqueKeysWithValues: reviews.map { ($0.id, $0.rounds) })
        guard let previous else { return [] }
        return reviews.filter {
            $0.status == .needsReview && $0.rounds > (previous[$0.id] ?? 0)
        }
    }

    func isWaiting(_ id: Int64, round: Int64) -> Bool {
        waitingIDs.contains(id) && rounds?[id] == round
    }
}

/// Notification identifiers and click targets include the inbox, so a trial
/// database cannot replace or open a review from the regular inbox.
enum ReviewNotification {
    static func databaseKey(_ path: String) -> String {
        URL(fileURLWithPath: path).standardizedFileURL.resolvingSymlinksInPath().path
    }

    static func identifier(database: String, review: Int64, round: Int64) -> String {
        "review-desk.\(Data(database.utf8).base64EncodedString()).\(review).\(round)"
    }

    static func request(for review: ReviewSummary, database: String) -> UNNotificationRequest {
        let content = UNMutableNotificationContent()
        content.title = review.rounds > 1 ? "New revision ready" : "Review ready"
        content.subtitle = review.repoName
        let author = review.agent.flatMap { $0.isEmpty ? nil : $0 } ?? "An agent"
        content.body = review.rounds > 1
            ? "\(author) submitted round \(review.rounds) of “\(review.title)”."
            : "\(author) submitted “\(review.title)” for review."
        content.userInfo = ["database": database, "reviewID": String(review.id), "round": String(review.rounds)]
        return UNNotificationRequest(identifier: identifier(database: database, review: review.id, round: review.rounds),
                                     content: content, trigger: nil)
    }

    static func reviewID(database: String?, id: String?, currentDatabase: String) -> Int64? {
        guard database == currentDatabase, let id, let number = Int64(id), number > 0 else { return nil }
        return number
    }
}

@Observable @MainActor
final class ReviewNotifications: NSObject, UNUserNotificationCenterDelegate {
    private(set) var enabled: Bool
    var showBadge: Bool {
        didSet { defaults.set(showBadge, forKey: "reviewDeskDockBadge"); updateBadge() }
    }
    private(set) var authorization: UNAuthorizationStatus?
    private(set) var requestingPermission = false
    private(set) var waitingCount = 0
    private(set) var error: String?

    @ObservationIgnored var openReview: ((Int64) -> Void)? {
        didSet {
            if let pendingReview, let openReview {
                self.pendingReview = nil
                openReview(pendingReview)
            }
        }
    }
    @ObservationIgnored var openWindow: (() -> Void)?
    @ObservationIgnored var reportError: ((Error) -> Void)?
    @ObservationIgnored private var pendingReview: Int64?
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var center: UNUserNotificationCenter?
    @ObservationIgnored private var database: String?
    @ObservationIgnored private var activity = ReviewActivity()

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        enabled = defaults.bool(forKey: "reviewDeskNotifications")
        showBadge = defaults.object(forKey: "reviewDeskDockBadge") as? Bool ?? true
        super.init()
    }

    /// Called during application launch, before notification responses arrive.
    /// Tests and snapshot renders never connect to the system notification center.
    func start() {
        guard center == nil else { return }
        do {
            let path: String = try Core.call(["op": "db_path"])
            database = ReviewNotification.databaseKey(path)
        } catch {
            self.error = "Could not start review notifications: \(error.localizedDescription)"
            return
        }
        let center = UNUserNotificationCenter.current()
        self.center = center
        center.delegate = self
        refreshAuthorization()
    }

    func observe(_ reviews: [ReviewSummary]) {
        guard let center, let database else { return }
        let arrivals = activity.observe(reviews)
        waitingCount = activity.waitingIDs.count
        updateBadge()
        removeOutdatedNotifications()
        guard enabled, authorization == .authorized || authorization == .provisional else { return }
        for review in arrivals {
            let request = ReviewNotification.request(for: review, database: database)
            Task { [weak self] in
                guard let self, self.enabled, self.activity.isWaiting(review.id, round: review.rounds) else { return }
                do {
                    try await center.add(request)
                    // A decision can arrive while macOS is accepting the alert.
                    if !self.enabled || !self.activity.isWaiting(review.id, round: review.rounds) {
                        center.removeDeliveredNotifications(withIdentifiers: [request.identifier])
                    }
                } catch {
                    let message = "Could not deliver a review notification: \(error.localizedDescription)"
                    self.error = message
                    self.reportError?(CoreError(message: message))
                }
            }
        }
    }

    private func updateBadge() {
        guard center != nil else { return }
        NSApp.dockTile.badgeLabel = showBadge && waitingCount > 0 ? String(waitingCount) : nil
    }

    private func removeOutdatedNotifications() {
        guard let center, let database else { return }
        Task {
            let delivered = await center.deliveredNotifications()
            let outdated = delivered.filter {
                let info = $0.request.content.userInfo
                guard info["database"] as? String == database,
                      let id = (info["reviewID"] as? String).flatMap(Int64.init),
                      let round = (info["round"] as? String).flatMap(Int64.init) else { return false }
                return !enabled || !activity.isWaiting(id, round: round)
            }
            center.removeDeliveredNotifications(withIdentifiers: outdated.map { $0.request.identifier })
        }
    }

    func refreshAuthorization() {
        guard let center else { return }
        Task { authorization = await center.notificationSettings().authorizationStatus }
    }

    func setEnabled(_ value: Bool) {
        guard let center, !requestingPermission else { return }
        error = nil
        if !value {
            enabled = false
            defaults.set(false, forKey: "reviewDeskNotifications")
            removeOutdatedNotifications()
            return
        }
        requestingPermission = true
        Task {
            defer { requestingPermission = false }
            do {
                enabled = try await center.requestAuthorization(options: [.alert, .badge])
                defaults.set(enabled, forKey: "reviewDeskNotifications")
                authorization = await center.notificationSettings().authorizationStatus
            } catch {
                self.error = "Could not enable notifications: \(error.localizedDescription)"
            }
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
        willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        let info = notification.request.content.userInfo
        let database = info["database"] as? String
        let id = (info["reviewID"] as? String).flatMap(Int64.init)
        let round = (info["round"] as? String).flatMap(Int64.init)
        Task { @MainActor [weak self] in
            guard let self, self.enabled, database == self.database, let id, let round,
                  self.activity.isWaiting(id, round: round) else { completionHandler([]); return }
            completionHandler([.banner, .list])
        }
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse, withCompletionHandler completionHandler: @escaping () -> Void) {
        let info = response.notification.request.content.userInfo
        let database = info["database"] as? String
        let review = info["reviewID"] as? String
        let isOpen = response.actionIdentifier == UNNotificationDefaultActionIdentifier
        Task { @MainActor [weak self] in
            defer { completionHandler() }
            guard isOpen, let self, let currentDatabase = self.database,
                  let id = ReviewNotification.reviewID(database: database, id: review, currentDatabase: currentDatabase)
            else { return }
            if let openReview = self.openReview { openReview(id) }
            else { self.pendingReview = id }
        }
    }
}
