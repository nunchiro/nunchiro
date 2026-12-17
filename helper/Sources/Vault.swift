import Foundation
import LocalAuthentication
import Security

/// Where a saved sign-in belongs: one app of one maker, and one address when its screen is a page.
struct VaultPlace: Equatable {
    let bundleId: String
    let teamId: String
    let origin: String?

    static func == (lhs: VaultPlace, rhs: VaultPlace) -> Bool {
        HandsPolicy.asciiEqualIgnoreCase(lhs.bundleId, rhs.bundleId) && lhs.teamId == rhs.teamId && lhs.origin == rhs.origin
    }
}

/// All of a saved sign-in that may leave the helper.
struct VaultHeader: Codable {
    let id: String
    let label: String
    let bundleId: String
    let teamId: String
    let origin: String?
    let createdAtMs: UInt64
    var usedAtMs: UInt64?
    var hasPassword: Bool
    /// How its one-time codes are made. Nil: it makes none.
    var code: OneTimeCode.Shape?
    /// The last step a code was made for.
    var lastStep: UInt64?

    var place: VaultPlace { VaultPlace(bundleId: bundleId, teamId: teamId, origin: origin) }

    func dict(once: Bool) -> [String: Any] {
        var out: [String: Any] = [
            "id": id,
            "label": label,
            "app_bundle_id": bundleId,
            "team_id": teamId,
            "has_password": hasPassword,
            "has_totp": code != nil,
            "once": once,
            "created_at_ms": NSNumber(value: createdAtMs),
        ]
        if let origin { out["origin"] = origin }
        if let usedAtMs { out["used_at_ms"] = NSNumber(value: usedAtMs) }
        return out
    }
}

/// One sign-in with its secrets, as it lies in the keychain: the header as JSON, then the password, then the key of its
/// codes. The secrets are never part of the JSON, so no decoder makes a string of them.
struct VaultRecord {
    var header: VaultHeader
    var password: SecretBytes?
    var key: SecretBytes?

    static let version: UInt8 = 1
    static let largest = 16 * 1024

    func sealed() throws -> SecretBytes {
        let head = try JSONEncoder().encode(header)
        var out: [UInt8] = [Self.version]
        out.reserveCapacity(64 + head.count + (password?.count ?? 0) + (key?.count ?? 0))
        defer { out.withUnsafeMutableBytes { if let base = $0.baseAddress { memset_s(base, $0.count, 0, $0.count) } } }
        func part(_ bytes: UnsafeRawBufferPointer) {
            withUnsafeBytes(of: UInt32(bytes.count).bigEndian) { out.append(contentsOf: $0) }
            out.append(contentsOf: bytes)
        }
        head.withUnsafeBytes(part)
        for secret in [password, key] {
            if let secret { secret.withBytes(part) } else { part(UnsafeRawBufferPointer(start: nil, count: 0)) }
        }
        return SecretBytes(out)
    }

    /// Nil for anything that is not whole.
    init?(_ sealed: SecretBytes) {
        let parts: (Data, SecretBytes, SecretBytes)? = sealed.withBytes { raw in
            guard raw.count <= Self.largest, raw.first == Self.version else { return nil }
            var at = 1
            func part() -> UnsafeRawBufferPointer.SubSequence? {
                guard at + 4 <= raw.count else { return nil }
                let length = raw[at..<at + 4].reduce(0) { $0 << 8 | Int($1) }
                at += 4
                guard length <= raw.count - at else { return nil }
                defer { at += length }
                return raw[at..<at + length]
            }
            guard let head = part(), let password = part(), let key = part(), at == raw.count else { return nil }
            return (Data(head), SecretBytes(password), SecretBytes(key))
        }
        guard let (head, password, key) = parts, let header = try? JSONDecoder().decode(VaultHeader.self, from: head),
              header.hasPassword == (password.count > 0), (header.code != nil) == (key.count > 0)
        else { return nil }
        self.init(header: header, password: password.count > 0 ? password : nil, key: key.count > 0 ? key : nil)
    }

    init(header: VaultHeader, password: SecretBytes?, key: SecretBytes?) {
        self.header = header
        self.password = password
        self.key = key
    }
}

/// Why the vault does not give or take anything. The core reads the word after the code.
enum VaultRefusal: String, Error, LocalizedError {
    case locked = "keychain_locked"
    case unsigned = "unsigned_build"
    case declined = "owner_declined"
    case missing = "no_such_item"
    case elsewhere = "item_of_another_place"
    case stuck = "item_not_removed"

    var errorDescription: String? {
        let words: String
        switch self {
        case .locked: words = "the Mac's keychain did not open the saved sign-ins"
        case .unsigned: words = "this build of Nunchiro Hands is not signed by its maker, so it saves no sign-ins"
        case .declined: words = "the owner did not confirm with Touch ID or the Mac's password"
        case .missing: words = "this sign-in is not there any more"
        case .elsewhere: words = "this sign-in was saved for another app or address"
        case .stuck: words = "the Mac's keychain kept a saved sign-in"
        }
        return "hands_vault_locked: \(rawValue): \(words)"
    }
}

/// Where the sealed records lie. The self-test has its own in memory and never touches a keychain.
protocol VaultStore {
    func ids() throws -> [String]
    func read(_ id: String) throws -> SecretBytes
    func write(_ id: String, _ data: SecretBytes) throws
    func delete(_ id: String) throws
}

// MARK: - The login keychain

/// Generic passwords of the service `<this app's bundle id>.vault`. No other item is ever asked for, and no call here can
/// bring up a dialog of the keychain: it fails instead.
struct KeychainVaultStore: VaultStore {
    let service: String

    /// Once for the whole process and before its first keychain call.
    private static let dialogsOff: Bool = SecKeychainSetUserInteractionAllowed(false) == errSecSuccess

    private func query(_ id: String?) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrSynchronizable as String: false,
            kSecUseAuthenticationUI as String: kSecUseAuthenticationUIFail,
        ]
        if let id { query[kSecAttrAccount as String] = id }
        return query
    }

    private static func refusal(_ status: OSStatus) -> VaultRefusal {
        status == errSecItemNotFound ? .missing : .locked
    }

    /// Reading and writing need a program that the keychain can tell from any other. Deleting does not.
    private func requireSigned() throws {
        guard Self.dialogsOff else { throw VaultRefusal.locked }
        guard Self.hardened(), Self.signed(as: Bundle.main.bundleIdentifier) else { throw VaultRefusal.unsigned }
    }

    func ids() throws -> [String] {
        guard Self.dialogsOff else { throw VaultRefusal.locked }
        var query = query(nil)
        query[kSecMatchLimit as String] = kSecMatchLimitAll
        query[kSecReturnAttributes as String] = true
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess, let items = found as? [[String: Any]] else { throw Self.refusal(status) }
        return items.compactMap { $0[kSecAttrAccount as String] as? String }
    }

    func read(_ id: String) throws -> SecretBytes {
        try requireSigned()
        guard try ours(id) else { throw VaultRefusal.locked }
        var query = query(id)
        query[kSecReturnData as String] = true
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        guard status == errSecSuccess, let data = found as? Data else { throw Self.refusal(status) }
        return SecretBytes(data)
    }

    func write(_ id: String, _ data: SecretBytes) throws {
        try requireSigned()
        let bytes = data.withBytes { Data($0) }
        do {
            // Never over an item that is not ours or does not open: its access list would stay as it is.
            guard try ours(id) else { throw VaultRefusal.locked }
            let status = SecItemUpdate(query(id) as CFDictionary, [kSecValueData as String: bytes] as CFDictionary)
            guard status == errSecSuccess else { throw Self.refusal(status) }
            return
        } catch VaultRefusal.missing {}
        var item = query(id)
        item.removeValue(forKey: kSecUseAuthenticationUI as String)
        item[kSecAttrLabel as String] = service
        item[kSecAttrAccess as String] = try Self.onlyThisApp(service)
        item[kSecValueData as String] = bytes
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else { throw Self.refusal(status) }
    }

    func delete(_ id: String) throws {
        guard Self.dialogsOff else { throw VaultRefusal.locked }
        let status = SecItemDelete(query(id) as CFDictionary)
        if status == errSecItemNotFound { throw VaultRefusal.missing }
        // `errSecInvalidOwnerEdit`: a copy of the app from another folder made it.
        guard status == errSecSuccess else { throw VaultRefusal.stuck }
    }

    /// An access list that names this program alone.
    private static func onlyThisApp(_ service: String) throws -> SecAccess {
        var me: SecTrustedApplication?
        var access: SecAccess?
        guard SecTrustedApplicationCreateFromPath(nil, &me) == errSecSuccess, let me,
              SecAccessCreate(service as CFString, [me] as CFArray, &access) == errSecSuccess, let access
        else { throw VaultRefusal.locked }
        return access
    }

    /// Whether every entry of the item's access list that may read it or change the list names this program only, as
    /// `start_secrets.rs` asks of the core's own item.
    private func ours(_ id: String) throws -> Bool {
        var query = query(id)
        query[kSecReturnRef as String] = true
        var found: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &found)
        guard status == errSecSuccess, let found, CFGetTypeID(found) == SecKeychainItemGetTypeID() else {
            throw Self.refusal(status)
        }
        var access: SecAccess?
        guard SecKeychainItemCopyAccess(found as! SecKeychainItem, &access) == errSecSuccess, let access,
              let me = Self.name(of: nil)
        else { throw VaultRefusal.locked }
        var readers = 0
        for (right, reads) in [
            (kSecACLAuthorizationDecrypt, true), (kSecACLAuthorizationChangeACL, false), (kSecACLAuthorizationAny, true),
        ] {
            for acl in SecAccessCopyMatchingACLList(access, right) as? [SecACL] ?? [] {
                var apps: CFArray?
                var text: CFString?
                var prompt = SecKeychainPromptSelector()
                guard SecACLCopyContents(acl, &apps, &text, &prompt) == errSecSuccess else { throw VaultRefusal.locked }
                // No list at all means any program.
                guard let apps = apps as? [SecTrustedApplication] else { return false }
                guard apps.allSatisfy({ Self.name(of: $0) == me }) else { return false }
                if reads { readers += apps.count }
            }
        }
        return readers > 0
    }

    /// What the keychain calls a program; nil for this one.
    private static func name(of app: SecTrustedApplication?) -> Data? {
        var app = app
        if app == nil, SecTrustedApplicationCreateFromPath(nil, &app) != errSecSuccess { return nil }
        guard let app else { return nil }
        var data: CFData?
        return SecTrustedApplicationCopyData(app, &data) == errSecSuccess ? data as Data? : nil
    }

    /// The kernel started this process with the hardened runtime, so no library of another program is in it.
    static func hardened() -> Bool {
        var flags: UInt32 = 0
        return csops(getpid(), 0, &flags, MemoryLayout<UInt32>.size) == 0 && flags & 0x0001_0000 != 0
    }

    /// The hardened runtime and the access list both let an ad hoc copy at this path pass. Only a certificate with a team,
    /// valid for this bundle id, tells the real app from it.
    static func signed(as bundleId: String?) -> Bool {
        var code: SecCode?
        guard let bundleId, SecCodeCopySelf([], &code) == errSecSuccess, let code,
              SecCodeCheckValidity(code, [], nil) == errSecSuccess
        else { return false }
        var info: CFDictionary?
        let flags = SecCSFlags(rawValue: kSecCSSigningInformation)
        guard SecCodeCopySigningInformation(unsafeBitCast(code, to: SecStaticCode.self), flags, &info) == errSecSuccess,
              let rule = requirement(bundleId: bundleId, info: info as? [String: Any] ?? [:])
        else { return false }
        var wanted: SecRequirement?
        return SecRequirementCreateWithString(rule as CFString, [], &wanted) == errSecSuccess
            && SecCodeCheckValidity(code, [], wanted) == errSecSuccess
    }

    /// What the signature must prove. Nil when it names no team, as an ad hoc or a self-made signature does not.
    static func requirement(bundleId: String, info: [String: Any]) -> String? {
        guard let team = info[kSecCodeInfoTeamIdentifier as String] as? String, team != HandsPolicy.applePlatformTeamId,
              info[kSecCodeInfoIdentifier as String] as? String == bundleId
        else { return nil }
        return try? HandsPolicy.buildRequirementString(signingId: bundleId, expectedTeamId: team)
    }
}

@_silgen_name("csops")
private func csops(_ pid: pid_t, _ ops: UInt32, _ useraddr: UnsafeMutableRawPointer, _ usersize: Int) -> Int32

// MARK: - The vault

/// The saved sign-ins and those for one use. Only `SecretFill` and the panels of this app read a secret out of it.
final class Vault: @unchecked Sendable {
    static let shared = Vault(
        store: KeychainVaultStore(service: "\(Bundle.main.bundleIdentifier ?? "dev.nunchiro.unknown").vault"),
        askOwner: Vault.touchID)

    /// How long something for one use waits for its use. The app closes after five idle minutes, and it goes with it.
    static let onceSeconds: Double = 15 * 60

    private struct Once {
        var record: VaultRecord
        let session: String
        let until: Double
    }

    /// A password or a code that is ready for one write.
    struct Ready {
        let value: SecretBytes
        fileprivate let once: (id: String, code: Bool)?
    }

    enum Take {
        case ready(Ready)
        /// The next code comes later than a job may wait.
        case later(seconds: Double)
    }

    private let store: any VaultStore
    private let askOwner: (String) async -> Bool
    private let clock: () -> Double
    private let lock = NSRecursiveLock()
    private var once: [String: Once] = [:]
    private var ownerConfirmed = false
    /// Guards the codes of this run also when the keychain does not take the step.
    private var steps: [String: UInt64] = [:]

    init(
        store: any VaultStore, askOwner: @escaping (String) async -> Bool,
        clock: @escaping () -> Double = { Date().timeIntervalSince1970 }
    ) {
        self.store = store
        self.askOwner = askOwner
        self.clock = clock
    }

    private static func touchID(_ reason: String) async -> Bool {
        let context = LAContext()
        // A prompt that nobody answers must not hold the app's one worker.
        let end = Task {
            try? await Task.sleep(nanoseconds: 60_000_000_000)
            if !Task.isCancelled { context.invalidate() }
        }
        defer { end.cancel() }
        return (try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
    }

    /// Touch ID or the Mac's password, once while this app runs. What is for one use needs none: the owner typed it now.
    func unlock(item: String?, reason: String) async throws {
        let open = lock.withLock { ownerConfirmed || item.map { live($0) != nil } ?? false }
        if open { return }
        guard await askOwner(reason) else { throw VaultRefusal.declined }
        lock.withLock { ownerConfirmed = true }
    }

    private func requireUnlocked() throws {
        guard ownerConfirmed else { throw VaultRefusal.declined }
    }

    private func live(_ id: String) -> Once? {
        let now = clock()
        once = once.filter { now < $0.value.until }
        return once[id]
    }

    private func load(_ id: String) throws -> VaultRecord {
        guard let record = VaultRecord(try store.read(id)), record.header.id == id else { throw VaultRefusal.missing }
        return record
    }

    /// The sign-ins for one place, without Touch ID: a card shows their names only.
    func list(place: VaultPlace, session: String) throws -> [[String: Any]] {
        try lock.withLock {
            _ = live("")
            let here = once.values.filter { $0.session == session && $0.record.header.place == place }
                .map { $0.record.header.dict(once: true) }
            do {
                return here + (try saved().filter { $0.place == place }.map { $0.dict(once: false) })
            } catch VaultRefusal.unsigned where !here.isEmpty {
                return here
            }
        }
    }

    /// Every saved sign-in, for the settings.
    func listAll() throws -> [[String: Any]] {
        try lock.withLock {
            try requireUnlocked()
            return try saved().map { $0.dict(once: false) }
        }
    }

    private func saved() throws -> [VaultHeader] {
        try store.ids().compactMap { id in
            do { return try load(id).header } catch VaultRefusal.missing { return nil }
        }.sorted { ($0.label, $0.id) < ($1.label, $1.id) }
    }

    /// Keeps what the owner typed in the panel. `session` is set for one use only.
    func add(
        place: VaultPlace, label: String, password: SecretBytes?, code: OneTimeCode?, onlyFor session: String?
    ) throws -> [String: Any] {
        try lock.withLock {
            let header = VaultHeader(
                id: UUID().uuidString.lowercased(), label: label, bundleId: place.bundleId, teamId: place.teamId,
                origin: place.origin, createdAtMs: UInt64(clock() * 1000), usedAtMs: nil, hasPassword: password != nil,
                code: code?.shape, lastStep: nil)
            let record = VaultRecord(header: header, password: password, key: code?.key)
            if let session {
                _ = live("")
                once[header.id] = Once(record: record, session: session, until: clock() + Self.onceSeconds)
                DispatchQueue.global().asyncAfter(deadline: .now() + Self.onceSeconds + 1) { [weak self] in
                    self?.lock.withLock { _ = self?.live("") }
                }
            } else {
                try store.write(header.id, try record.sealed())
            }
            return header.dict(once: session != nil)
        }
    }

    func hasSaved(label: String, at place: VaultPlace) throws -> Bool {
        try lock.withLock { try saved().contains { $0.place == place && $0.label == label } }
    }

    /// Gets a password or the next code ready. A code counts as used from here on, whatever happens to it. `wait` gets
    /// the seconds until the next code and says whether it waited them out.
    func take(
        _ id: String, code wantsCode: Bool, place: VaultPlace, session: String, wait: (Double) throws -> Void
    ) throws -> Take {
        let (seconds, step) = try lock.withLock { () -> (Double, UInt64?) in
            let record = try record(id, place: place, session: session)
            guard wantsCode else { return (0, nil) }
            guard let key = Self.codes(record) else { throw VaultRefusal.missing }
            let last = [record.header.lastStep, steps[id]].compactMap { $0 }.max()
            let next = key.next(now: clock(), last: last)
            return (next.wait, next.step)
        }
        if seconds > OneTimeCode.longestWait { return .later(seconds: seconds) }
        if seconds > 0 { try wait(seconds) }
        return try lock.withLock {
            var record = try record(id, place: place, session: session)
            let isOnce = once[id] != nil
            var value = record.password
            if let step {
                guard (steps[id] ?? 0) < step, let key = Self.codes(record) else { throw VaultRefusal.missing }
                steps[id] = step
                record.header.lastStep = step
                value = key.code(step: step)
            }
            guard let value else { throw VaultRefusal.missing }
            if !isOnce {
                record.header.usedAtMs = UInt64(clock() * 1000)
                try store.write(id, try record.sealed())
            }
            return .ready(Ready(value: value, once: isOnce ? (id, wantsCode) : nil))
        }
    }

    private static func codes(_ record: VaultRecord) -> OneTimeCode? {
        guard let key = record.key, let shape = record.header.code else { return nil }
        return OneTimeCode(key: key, shape: shape)
    }

    private func record(_ id: String, place: VaultPlace, session: String) throws -> VaultRecord {
        let record: VaultRecord
        if let held = live(id) {
            guard held.session == session else { throw VaultRefusal.elsewhere }
            record = held.record
        } else {
            try requireUnlocked()
            record = try load(id)
        }
        guard record.header.place == place else { throw VaultRefusal.elsewhere }
        return record
    }

    /// The write goes out now: what was for one use is gone, whether the app keeps it or not.
    func spend(_ ready: Ready) {
        guard let (id, code) = ready.once else { return }
        lock.withLock {
            guard var held = once[id] else { return }
            if code {
                held.record.key = nil
                held.record.header.code = nil
            } else {
                held.record.password = nil
                held.record.header.hasPassword = false
            }
            once[id] = held.record.password == nil && held.record.key == nil ? nil : held
        }
    }

    func remove(_ id: String) throws {
        try lock.withLock {
            if once.removeValue(forKey: id) != nil { return }
            try requireUnlocked()
            try store.delete(id)
        }
    }

    /// Deletes every item of this app's service, also one that does not open.
    func wipe() throws {
        try lock.withLock {
            once.removeAll()
            try requireUnlocked()
            for id in try store.ids() {
                do { try store.delete(id) } catch VaultRefusal.missing {}
            }
            guard try store.ids().isEmpty else { throw VaultRefusal.stuck }
        }
    }

    /// For the kill switch, which waits for nothing: when the vault is busy, the end of the process takes it all.
    func forgetOnce() {
        guard lock.try() else { return }
        once.removeAll()
        lock.unlock()
    }
}

// MARK: - Self-test

private final class MemoryVaultStore: VaultStore {
    var items: [String: SecretBytes] = [:]
    var refusal: VaultRefusal?

    func ids() throws -> [String] { try open(items.keys.sorted()) }
    func read(_ id: String) throws -> SecretBytes {
        guard let data = try open(items[id]) else { throw VaultRefusal.missing }
        return data
    }
    func write(_ id: String, _ data: SecretBytes) throws { items[id] = try open(data) }
    func delete(_ id: String) throws {
        guard items.removeValue(forKey: id) != nil else { throw VaultRefusal.missing }
    }
    private func open<T>(_ value: T) throws -> T {
        if let refusal { throw refusal }
        return value
    }
}

extension Vault {
    /// Waits for an async call from the test's one thread.
    private static func wait(_ body: @escaping @Sendable () async throws -> Void) throws {
        let done = DispatchSemaphore(value: 0)
        nonisolated(unsafe) var failure: Error?
        Task.detached {
            do { try await body() } catch { failure = error }
            done.signal()
        }
        done.wait()
        if let failure { throw failure }
    }

    static func runSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("Vault self-test failed: \(what)") }
        }
        func refusal(_ body: () throws -> Void) -> VaultRefusal? {
            do { try body() } catch { return error as? VaultRefusal }
            return nil
        }
        nonisolated(unsafe) var now = 86_400.0
        nonisolated(unsafe) var asked = 0
        nonisolated(unsafe) var says = false
        let store = MemoryVaultStore()
        func fresh() -> Vault { Vault(store: store, askOwner: { _ in asked += 1; return says }, clock: { now }) }
        let vault = fresh()
        let here = VaultPlace(bundleId: "com.example.App", teamId: "TEAM", origin: "https://a.com")
        let there = VaultPlace(bundleId: "com.example.App", teamId: "TEAM", origin: "https://b.com")
        let secret = SecretBytes("CANARY-pw".utf8)
        let code = try OneTimeCode(parsing: "GEZDGNBVGY3TQOJQ")
        func add(once session: String? = nil, label: String = "Work") throws -> String {
            let made = try vault.add(place: here, label: label, password: secret, code: code, onlyFor: session)
            return made["id"] as? String ?? ""
        }
        func take(_ vault: Vault, _ id: String, code: Bool = false, at: VaultPlace? = nil, for session: String = "s") throws -> Ready? {
            let taken = try vault.take(id, code: code, place: at ?? here, session: session) { now += $0 }
            if case .ready(let ready) = taken { return ready }
            return nil
        }

        // What is stored comes back whole, and nothing but the sealed record holds it.
        let saved = try add()
        let names = String(describing: try vault.list(place: here, session: "s"))
        try check(names.contains("Work") && !names.contains("CANARY") && !names.contains("GEZD"), "a list has no secret: \(names)")
        try check(try vault.list(place: there, session: "s").isEmpty, "another address has no item")
        let otherTeam = VaultPlace(bundleId: here.bundleId, teamId: "OTHER", origin: here.origin)
        try check(try vault.list(place: otherTeam, session: "s").isEmpty, "nor an app of another maker")
        guard let sealed = store.items[saved], let back = VaultRecord(sealed) else {
            throw HelperError.message("Vault self-test failed: the record does not open")
        }
        try check(back.password.map { $0 == secret } == true && back.key.map { $0 == code.key } == true, "the record is whole")
        let cut = sealed.withBytes { SecretBytes($0.dropLast()) }
        try check(VaultRecord(cut) == nil && VaultRecord(SecretBytes([9])) == nil, "a cut record is none")

        // The owner confirms once while the app runs, and not before they were asked.
        try check(refusal { _ = try take(vault, saved) } == .declined, "a saved password needs the owner")
        try check(refusal { _ = try vault.listAll() } == .declined, "so does the list of all")
        try check(refusal { try vault.wipe() } == .declined, "and the wipe")
        let no = refusal { try wait { try await vault.unlock(item: nil, reason: "") } }
        try check(no == .declined && asked == 1, "a no stays a no")
        says = true
        try wait { try await vault.unlock(item: nil, reason: "") }
        try wait { try await vault.unlock(item: nil, reason: "") }
        try check(asked == 2, "one yes is enough for this run")
        try check(try take(vault, saved).map { $0.value == secret } == true, "then the password is there")
        try check(refusal { _ = try take(vault, saved, at: there) } == .elsewhere, "and only for its own place")

        // One code, one use: also in the next run of the app.
        let first = try take(vault, saved, code: true)
        try check(first != nil && (try take(vault, saved, code: true)) == nil, "the code of this step is not given twice")
        let next = fresh()
        try wait { try await next.unlock(item: nil, reason: "") }
        try check(try take(next, saved, code: true) == nil, "nor after a restart of the app")
        now += 26
        let before = now
        try check(try take(next, saved, code: true) != nil && now - before == 4, "it waits for a step that comes soon")

        // For one use: this session, this place, no Touch ID, 15 minutes, gone at its use.
        let once = try add(once: "s")
        try check(store.items[once] == nil, "what is for one use is not stored")
        let before2 = asked
        let locked = fresh()
        let only = try locked.add(place: here, label: "x", password: secret, code: code, onlyFor: "s")["id"] as? String ?? ""
        try wait { try await locked.unlock(item: only, reason: "") }
        try check(asked == before2, "the owner typed it a moment ago")
        try check(refusal { _ = try take(vault, once, for: "other") } == .elsewhere, "another session does not get it")
        try check(try vault.list(place: here, session: "other").allSatisfy { $0["once"] as? Bool == false }, "nor see it")
        guard let ready = try take(vault, once) else { throw HelperError.message("Vault self-test failed: one use") }
        try check(try take(vault, once) != nil, "a write that did not happen does not use it up")
        vault.spend(ready)
        try check(refusal { _ = try take(vault, once) } == .missing, "a password for one use is gone after it")
        guard let digits = try take(vault, once, code: true) else { throw HelperError.message("Vault self-test failed: one code") }
        vault.spend(digits)
        try check(refusal { _ = try take(vault, once, code: true) } == .missing, "and so is the key of its code")
        let late = try add(once: "s")
        now += onceSeconds
        try check(refusal { _ = try take(vault, late) } == .missing, "it ends after 15 minutes")

        // Remove, wipe, and a keychain that does not open.
        let second = try add(label: "Two")
        try vault.remove(saved)
        try check(try vault.listAll().count == 1 && refusal { try vault.remove(saved) } == .missing, "a removed item is gone")
        _ = try add(once: "s")
        store.items["broken"] = SecretBytes([1, 2])
        try vault.wipe()
        try check(store.items.isEmpty && (try vault.list(place: here, session: "s")).isEmpty, "a wipe leaves nothing: \(second)")
        store.refusal = .locked
        try check(refusal { _ = try vault.listAll() } == .locked, "a closed keychain is told")
        try check(VaultRefusal.locked.localizedDescription.hasPrefix("hands_vault_locked: keychain_locked: "), "by its code")

        // A build without a maker's signature never gets to the keychain.
        let bundle = "dev.nunchiro.app.hands"
        func rule(_ team: String?, _ name: String = bundle) -> String? {
            var info = [kSecCodeInfoIdentifier as String: name]
            info[kSecCodeInfoTeamIdentifier as String] = team
            return KeychainVaultStore.requirement(bundleId: bundle, info: info)
        }
        try check(rule(nil) == nil && rule("") == nil, "ad hoc and self-made signatures have no team")
        try check(rule("ABCDE12345", "dev.nunchiro.other") == nil, "another program of the same maker")
        try check(rule("ABCDE12345")?.contains("ABCDE12345") == true, "a signed build must prove its team")
        if !KeychainVaultStore.signed(as: Bundle.main.bundleIdentifier) {
            let real = KeychainVaultStore(service: "dev.nunchiro.self-test.vault")
            try check(refusal { _ = try real.read("x") } == .unsigned, "this unsigned build reads nothing")
            try check(refusal { try real.write("x", secret) } == .unsigned, "and writes nothing")
        }
    }
}
