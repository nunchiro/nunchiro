import EventKit
import Foundation

enum CalendarBridge {
    private static let isoFormatter: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return f
    }()

    private static let isoPlainFormatter: ISO8601DateFormatter = {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime]
        return f
    }()

    private static let localFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone.current
        f.dateFormat = "yyyy-MM-dd'T'HH:mm:ss"
        return f
    }()

    static func parseISO(_ raw: String) -> Date? {
        isoFormatter.date(from: raw)
            ?? isoPlainFormatter.date(from: raw)
            ?? localFormatter.date(from: raw)
    }

    static func formatISO(_ date: Date) -> String {
        isoPlainFormatter.string(from: date)
    }

    static func ensureAccess(store: EKEventStore) async throws {
        let status = EKEventStore.authorizationStatus(for: .event)
        if status == .fullAccess { return }
        if status == .denied || status == .restricted {
            throw HelperError.message("hands_permission_denied: Calendar full access denied for Nunchiro Hands")
        }
        let granted = try await store.requestFullAccessToEvents()
        if !granted {
            throw HelperError.message("hands_permission_denied: Calendar full access not granted")
        }
    }

    static func list(args: [String: Any]) async throws -> [String: Any] {
        let store = EKEventStore()
        try await ensureAccess(store: store)
        let now = Date()
        let start = (args["from"] as? String).flatMap(parseISO) ?? now.addingTimeInterval(-24 * 3600)
        let end = (args["to"] as? String).flatMap(parseISO) ?? now.addingTimeInterval(7 * 24 * 3600)
        guard end > start else {
            throw HelperError.message("calendar_list: `to` must be after `from`")
        }
        let targetCalendars: [EKCalendar]?
        if let filterName = args["calendar"] as? String {
            let matched = store.calendars(for: .event).filter { $0.title == filterName }
            guard !matched.isEmpty else {
                throw HelperError.message("calendar_list: calendar not found: \(filterName)")
            }
            targetCalendars = matched
        } else {
            targetCalendars = nil
        }
        let pred = store.predicateForEvents(withStart: start, end: end, calendars: targetCalendars)
        let events = store.events(matching: pred).sorted { $0.startDate < $1.startDate }
        return ["events": events.map(serializeEvent)]
    }

    static func get(args: [String: Any]) async throws -> [String: Any] {
        let store = EKEventStore()
        try await ensureAccess(store: store)
        guard let eventId = args["event_id"] as? String, !eventId.isEmpty else {
            throw HelperError.message("calendar_get: missing `event_id`")
        }
        guard let event = store.event(withIdentifier: eventId) else {
            throw HelperError.message("calendar_get: event not found")
        }
        if let filterName = args["calendar"] as? String, event.calendar.title != filterName {
            throw HelperError.message("calendar_get: event is not in calendar \(filterName)")
        }
        return ["event": serializeEvent(event)]
    }

    static func create(args: [String: Any]) async throws -> [String: Any] {
        let store = EKEventStore()
        try await ensureAccess(store: store)
        guard let summary = args["summary"] as? String, !summary.isEmpty else {
            throw HelperError.message("calendar_create: missing `summary`")
        }
        guard let startStr = args["startTime"] as? String, let start = parseISO(startStr),
              let endStr = args["endTime"] as? String, let end = parseISO(endStr),
              end > start else {
            throw HelperError.message("calendar_create: invalid `startTime`/`endTime`")
        }
        let event = EKEvent(eventStore: store)
        event.title = summary
        event.startDate = start
        event.endDate = end
        if let desc = args["description"] as? String { event.notes = desc }
        if let loc = args["location"] as? String { event.location = loc }
        if let calName = args["calendar"] as? String {
            guard let cal = store.calendars(for: .event).first(where: { $0.title == calName }) else {
                throw HelperError.message("calendar_create: calendar not found: \(calName)")
            }
            event.calendar = cal
        } else {
            event.calendar = store.defaultCalendarForNewEvents
        }
        // The owner can have stopped the helper while this job waited for access or read the store.
        try ActGate.shared.refuseIfEnding("calendar_create")
        try store.save(event, span: .thisEvent, commit: true)
        return ["event": serializeEvent(event)]
    }

    static func move(args: [String: Any]) async throws -> [String: Any] {
        let store = EKEventStore()
        try await ensureAccess(store: store)
        guard let eventId = args["event_id"] as? String, !eventId.isEmpty else {
            throw HelperError.message("calendar_move: missing `event_id`")
        }
        guard let startStr = args["startTime"] as? String, let start = parseISO(startStr),
              let endStr = args["endTime"] as? String, let end = parseISO(endStr),
              end > start else {
            throw HelperError.message("calendar_move: invalid `startTime`/`endTime`")
        }
        guard let event = store.event(withIdentifier: eventId),
              event.eventIdentifier == eventId else {
            throw HelperError.message("calendar_move: event not found")
        }
        // Exact-card pre-mutation verification of title and calendar identity.
        if let expectedTitle = (args["title"] as? String) ?? (args["summary"] as? String) {
            guard (event.title ?? "") == expectedTitle else {
                throw HelperError.message(
                    "calendar_move: event title mismatch (expected `\(expectedTitle)`, found `\(event.title ?? "")`)"
                )
            }
        }
        if let calName = args["calendar"] as? String {
            guard store.calendars(for: .event).contains(where: { $0.title == calName }) else {
                throw HelperError.message("calendar_move: calendar not found: \(calName)")
            }
            guard event.calendar.title == calName else {
                throw HelperError.message(
                    "calendar_move: event calendar mismatch (expected `\(calName)`, found `\(event.calendar.title)`)"
                )
            }
        }
        event.startDate = start
        event.endDate = end
        // The owner can have stopped the helper while this job waited for access or read the store.
        try ActGate.shared.refuseIfEnding("calendar_move")
        try store.save(event, span: .thisEvent, commit: true)
        return ["event": serializeEvent(event)]
    }

    private static func serializeEvent(_ event: EKEvent) -> [String: Any] {
        var row: [String: Any] = [
            "id": event.eventIdentifier ?? "",
            "title": event.title ?? "",
            "start": formatISO(event.startDate),
            "end": formatISO(event.endDate),
            "calendar": event.calendar.title,
            "all_day": event.isAllDay,
        ]
        if let loc = event.location, !loc.isEmpty { row["location"] = loc }
        if let notes = event.notes, !notes.isEmpty { row["notes"] = notes }
        return row
    }
}
