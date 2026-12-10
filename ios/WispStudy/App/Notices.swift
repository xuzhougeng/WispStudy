import BackgroundTasks
import SwiftUI
import UserNotifications

/// What the computer told of by itself (`Notice`): shown as a notification, kept on the shelf under 电脑上刚做完 until it
/// is opened or put away, and opened where it leads (接力: the conversation, or the library). docs/dev/mobile.md, "Told
/// when something is done".
@MainActor
@Observable
final class Notices {
    /// The background refresh that looks for notices while the app is not open (Info.plist's
    /// BGTaskSchedulerPermittedIdentifiers). When it runs is the system's to choose.
    nonisolated static let refreshTask = "com.wisp.study.ios.notices"
    /// How many the shelf keeps.
    static let kept = 20

    /// Not opened yet, the latest first.
    private(set) var recent: [Notice] = []
    /// The one to open next: a notification tapped, a row of the shelf. The shell opens it and clears it.
    var toOpen: Notice?
    /// The conversation on screen, which a notice about is not shown.
    var showing: String?
    /// The paper on screen (`paperKey`): a run's notice about it is not shown either, since its screen says what
    /// ended there itself (生成播客's row).
    var showingPaper: String?
    /// The last notice about the conversation on screen: it reads itself again, to show what was added.
    private(set) var freshened: Notice?
    /// Whether the system lets the app post notifications.
    private(set) var allowed: UNAuthorizationStatus = .notDetermined
    /// The ids of notices already heard, so one read again from another relay, or after a launch, is not shown twice.
    @ObservationIgnored private var heard: [String] = []
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let center: UNUserNotificationCenter?

    init(defaults: UserDefaults = .standard, center: UNUserNotificationCenter? = .current()) {
        self.defaults = defaults
        self.center = center
        if let data = defaults.data(forKey: "notices"), let kept = try? JSONDecoder().decode([Notice].self, from: data) { recent = kept }
        heard = defaults.stringArray(forKey: "noticesHeard") ?? []
    }

    /// A notice came. Shown unless it was heard before, or is about the conversation on screen while the app is in
    /// front; true when it was kept.
    @discardableResult
    func take(_ notice: Notice, active: Bool) -> Bool {
        guard !heard.contains(notice.id) else { return false }
        heard.append(notice.id)
        if heard.count > 200 { heard.removeFirst(heard.count - 200) }
        defaults.set(heard, forKey: "noticesHeard")
        if active, !notice.conversation.isEmpty, notice.conversation == showing {
            freshened = notice
            return false
        }
        if active, notice.what == .run, !notice.paper.isEmpty, Self.paperKey(library: notice.library, paper: notice.paper) == showingPaper {
            freshened = notice
            return false
        }
        // A newer word of the same conversation takes the place of the one before.
        recent.removeAll { !notice.conversation.isEmpty && $0.conversation == notice.conversation && $0.library == notice.library }
        recent.insert(notice, at: 0)
        if recent.count > Self.kept { recent.removeLast(recent.count - Self.kept) }
        save()
        post(notice)
        return true
    }

    /// Opened: off the shelf, its notification off the lock screen, and where it leads opened by the shell.
    func open(_ notice: Notice) {
        put(away: notice)
        toOpen = notice
    }

    /// Put away without opening.
    func put(away notice: Notice) {
        recent.removeAll { $0.id == notice.id }
        save()
        center?.removeDeliveredNotifications(withIdentifiers: [Self.key(notice)])
    }

    func clear() {
        let keys = recent.map(Self.key)
        recent = []
        save()
        center?.removeDeliveredNotifications(withIdentifiers: keys)
    }

    /// The pairing ended: nothing of that computer is kept.
    func forget() {
        clear()
        heard = []
        defaults.removeObject(forKey: "noticesHeard")
        toOpen = nil
    }

    /// Reads whether notifications are allowed.
    func lookAllowed() async {
        guard let center else { return }
        allowed = await center.notificationSettings().authorizationStatus
    }

    /// Asks the system once whether the app may post notifications (from the shelf's card, where it is clear why).
    func ask() async {
        guard let center else { return }
        _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
        await lookAllowed()
    }

    /// A notice's notification: one per conversation, which a newer word of it replaces, else one per notice.
    nonisolated static func key(_ notice: Notice) -> String {
        notice.library + "/" + (notice.conversation.isEmpty ? notice.id : notice.conversation)
    }

    /// The routes a notice opens, from the shelf: the library, and in it the conversation when it has one, or for a run
    /// about a paper (a podcast made), the paper.
    static func routes(_ notice: Notice) -> [Route] {
        let library = Route.library(id: notice.library, name: notice.libraryName)
        if !notice.conversation.isEmpty {
            return [library, .conversation(library: notice.library, id: notice.conversation, paper: notice.paper.isEmpty ? nil : notice.paper)]
        }
        if notice.what == .run, !notice.paper.isEmpty {
            return [library, .paper(library: notice.library, paper: notice.paper, title: "")]
        }
        return [library]
    }

    /// How `showingPaper` names a paper: its library and its id.
    nonisolated static func paperKey(library: String, paper: String) -> String { library + "/" + paper }

    private func save() {
        if let data = try? JSONEncoder().encode(recent) { defaults.set(data, forKey: "notices") }
    }

    private func post(_ notice: Notice) {
        guard let center, let data = try? JSONEncoder().encode(notice) else { return }
        let content = UNMutableNotificationContent()
        content.title = notice.libraryName
        content.body = notice.said
        content.sound = .default
        content.threadIdentifier = notice.library
        content.userInfo = ["notice": data]
        center.add(UNNotificationRequest(identifier: Self.key(notice), content: content, trigger: nil))
    }

    /// Asks the system to run the background refresh again in a while (at the earliest in 15 minutes; it decides).
    nonisolated static func scheduleRefresh() {
        let request = BGAppRefreshTaskRequest(identifier: refreshTask)
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(request)
    }
}

/// The notifications' delegate: a notice shown while the app is in front too, and a tap on one opened.
final class NoticeDelegate: NSObject, UNUserNotificationCenterDelegate, @unchecked Sendable {
    weak var model: AppModel?

    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .sound, .list]
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        if response.notification.request.content.userInfo["outbox"] as? Bool == true {
            await MainActor.run { [weak self] in self?.model?.showOutbox = true }
            return
        }
        guard let data = response.notification.request.content.userInfo["notice"] as? Data, let notice = try? JSONDecoder().decode(Notice.self, from: data) else { return }
        await MainActor.run { [weak self] in self?.model?.notices.open(notice) }
    }
}
