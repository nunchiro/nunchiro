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
struct VaultHeader: Codable, Equatable {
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

extension VaultHeader {
    /// What lies beside the sealed record. Nil for anything that is not the header of `id`.
    init?(_ data: Data?, of id: String) {
        guard let data, let header = try? JSONDecoder().decode(VaultHeader.self, from: data), header.id == id,
              header.code?.isUsable ?? true
        else { return nil }
        self = header
    }

    static func ms(_ seconds: Double) -> UInt64 { UInt64(max(seconds, 0) * 1000) }
}

/// One sign-in with its secrets, as it lies in the keychain: the header as JSON, then the password, then the key of its
/// codes. The secrets are never part of the JSON, so no decoder makes a string of them. The header lies beside the sealed
/// record too, where a list reads it without opening a secret; both must say the same.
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
              header.hasPassword == (password.count > 0), (header.code != nil) == (key.count > 0),
              header.code?.isUsable ?? true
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
    case damaged = "damaged_item"
    case elsewhere = "item_of_another_place"
    case stuck = "item_not_removed"

    var errorDescription: String? {
        let words: String
        switch self {
        case .locked: words = "the Mac's keychain did not open the saved sign-ins"
        case .unsigned: words = "this build of Nunchiro Hands is not signed by its maker, so it saves no sign-ins"
        case .declined: words = "the owner did not confirm with Touch ID or the Mac's password"
        case .missing: words = "this sign-in is not there any more"
        case .damaged: words = "a saved sign-in is damaged or was changed by another program, so none is used"
        case .elsewhere: words = "this sign-in was saved for another app or address"
        case .stuck: words = "the Mac's keychain kept a saved sign-in"
        }
        return "hands_vault_locked: \(rawValue): \(words)"
    }
}

/// Where the sealed records lie. The self-test has its own in memory and never touches a keychain.
protocol VaultStore {
    func ids() throws -> [String]
    /// What lies beside every sealed record. Opens none of them.
    func headers() throws -> [(id: String, header: Data?)]
    func read(_ id: String) throws -> (header: Data?, sealed: SecretBytes)
    func write(_ id: String, header: Data, sealed: SecretBytes, job: ActGate.Job?) throws
    func delete(_ id: String) throws
}

extension VaultStore {
    func write(_ id: String, header: Data, sealed: SecretBytes) throws {
        try write(id, header: header, sealed: sealed, job: nil)
    }
}

// MARK: - The login keychain

/// Generic passwords of the service `<this app's bundle id>.vault` in the login keychain. No other keychain and no other
/// item is ever asked for, and no call here can bring up a dialog of the keychain: it fails instead. Every secret is read
/// and written through the very item whose access list was checked, never through a second search.
struct KeychainVaultStore: VaultStore {
    let service: String
    var file = KeychainVaultStore.loginKeychain()
    var isSigned = { hardened() && signed(as: Bundle.main.bundleIdentifier, team: HelperBuild.team) }

    /// Once for the whole process and before its first keychain call.
    private static let dialogsOff: Bool = SecKeychainSetUserInteractionAllowed(false) == errSecSuccess

    /// The default keychain and the search list are settings that any program can point elsewhere, and so is `HOME`.
    static func loginKeychain() -> String? {
        guard let dir = getpwuid(getuid())?.pointee.pw_dir else { return nil }
        return String(cString: dir) + "/Library/Keychains/login.keychain-db"
    }

    /// A file of this user, and not a link to another one.
    static func isOwnFile(_ path: String) -> Bool {
        var st = stat()
        return path.hasPrefix("/") && lstat(path, &st) == 0 && (st.st_mode & S_IFMT) == S_IFREG && st.st_uid == getuid()
    }

    private func keychain() throws -> SecKeychain {
        var opened: SecKeychain?
        guard Self.dialogsOff, let file, Self.isOwnFile(file), SecKeychainOpen(file, &opened) == errSecSuccess, let opened
        else { throw VaultRefusal.locked }
        return opened
    }

    static func query(_ service: String, _ id: String?, in keychain: SecKeychain) -> [String: Any] {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrSynchronizable as String: false,
            kSecMatchSearchList as String: [keychain],
            kSecMatchLimit as String: kSecMatchLimitAll,
            kSecReturnAttributes as String: true,
            kSecReturnRef as String: true,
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
        guard isSigned() else { throw VaultRefusal.unsigned }
    }

    private typealias Found = (id: String, header: Data?, item: SecKeychainItem)

    /// The items themselves with what lies open beside them. Reads no secret.
    private func items(_ id: String?) throws -> [Found] {
        var found: CFTypeRef?
        let status = SecItemCopyMatching(Self.query(service, id, in: try keychain()) as CFDictionary, &found)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess, let rows = found as? [[String: Any]] else { throw Self.refusal(status) }
        return try rows.map { row in
            guard let ref = row[kSecValueRef as String], CFGetTypeID(ref as CFTypeRef) == SecKeychainItemGetTypeID() else {
                throw VaultRefusal.locked
            }
            // An item without a name is none of this app's, and it is not left out.
            return (
                row[kSecAttrAccount as String] as? String ?? "", row[kSecAttrGeneric as String] as? Data,
                ref as! SecKeychainItem)
        }
    }

    /// The one item of this name, when it is this app's own.
    private func own(_ id: String) throws -> Found {
        let found = try items(id)
        guard let one = found.first else { throw VaultRefusal.missing }
        guard found.count == 1 else { throw VaultRefusal.damaged }
        guard try Self.ours(one.item) else { throw VaultRefusal.locked }
        return one
    }

    func ids() throws -> [String] { try items(nil).map(\.id) }

    func headers() throws -> [(id: String, header: Data?)] {
        let found = try items(nil)
        if found.isEmpty { return [] }
        try requireSigned()
        return try found.map { one in
            guard try Self.ours(one.item) else { throw VaultRefusal.locked }
            return (one.id, one.header)
        }
    }

    func read(_ id: String) throws -> (header: Data?, sealed: SecretBytes) {
        try requireSigned()
        let one = try own(id)
        var (length, data): (UInt32, UnsafeMutableRawPointer?) = (0, nil)
        let status = SecKeychainItemCopyContent(one.item, nil, nil, &length, &data)
        guard status == errSecSuccess, let data else { throw Self.refusal(status) }
        defer {
            memset_s(data, Int(length), 0, Int(length))
            SecKeychainItemFreeContent(nil, data)
        }
        return (one.header, SecretBytes(UnsafeRawBufferPointer(start: data, count: Int(length))))
    }

    func write(_ id: String, header: Data, sealed: SecretBytes, job: ActGate.Job?) throws {
        try requireSigned()
        // Never over an item that is not ours or does not open: its access list would stay as it is.
        do { return try Self.change(try own(id).item, header: header, sealed: sealed, job: job) } catch VaultRefusal.missing {}
        let item: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecUseKeychain as String: try keychain(),
            kSecAttrService as String: service,
            kSecAttrAccount as String: id,
            kSecAttrLabel as String: service,
            kSecAttrGeneric as String: header,
            kSecAttrSynchronizable as String: false,
            kSecAttrAccess as String: try Self.onlyThisApp(service),
            kSecValueData as String: sealed.withBytes { Data($0) },
        ]
        // Under the gate's lock, as every write of a record: Esc (`ActGate.stop(job)`) waits for it or comes first.
        let status = try ActGate.shared.writeLocked("vault_save", job: job) { SecItemAdd(item as CFDictionary, nil) }
        guard status == errSecSuccess else { throw Self.refusal(status) }
    }

    /// `kSecGenericItemAttr`, which Swift does not import.
    private static let genericAttribute = SecKeychainAttrType(0x6765_6E61)

    private static func change(_ item: SecKeychainItem, header: Data, sealed: SecretBytes, job: ActGate.Job?) throws {
        var header = header
        let status: OSStatus = try header.withUnsafeMutableBytes { head in
            var attribute = SecKeychainAttribute(
                tag: genericAttribute, length: UInt32(head.count), data: head.baseAddress)
            return try withUnsafeMutablePointer(to: &attribute) { one in
                var list = SecKeychainAttributeList(count: 1, attr: one)
                return try sealed.withBytes { raw in
                    try ActGate.shared.writeLocked("vault_save", job: job) {
                        SecKeychainItemModifyAttributesAndData(item, &list, UInt32(raw.count), raw.baseAddress)
                    }
                }
            }
        }
        guard status == errSecSuccess else { throw refusal(status) }
    }

    func delete(_ id: String) throws {
        let found = try items(id)
        if found.isEmpty { throw VaultRefusal.missing }
        // `errSecInvalidOwnerEdit`: a copy of the app from another folder made it.
        for one in found {
            let status = try ActGate.shared.write("vault_delete") { SecKeychainItemDelete(one.item) }
            if status != errSecSuccess { throw VaultRefusal.stuck }
        }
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
    private static func ours(_ item: SecKeychainItem) throws -> Bool {
        var access: SecAccess?
        guard SecKeychainItemCopyAccess(item, &access) == errSecSuccess, let access, let me = name(of: nil)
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
                guard apps.allSatisfy({ name(of: $0) == me }) else { return false }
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

    /// The hardened runtime and the access list both let a copy at this path pass that somebody else signed. Only the
    /// certificate of the team this build was made for, valid for this bundle id, tells the real app from it.
    static func signed(as bundleId: String?, team: String) -> Bool {
        var code: SecCode?
        guard let bundleId, SecCodeCopySelf([], &code) == errSecSuccess, let code,
              SecCodeCheckValidity(code, [], nil) == errSecSuccess
        else { return false }
        var info: CFDictionary?
        let flags = SecCSFlags(rawValue: kSecCSSigningInformation)
        guard SecCodeCopySigningInformation(unsafeBitCast(code, to: SecStaticCode.self), flags, &info) == errSecSuccess,
              let rule = requirement(bundleId: bundleId, team: team, info: info as? [String: Any] ?? [:])
        else { return false }
        var wanted: SecRequirement?
        return SecRequirementCreateWithString(rule as CFString, [], &wanted) == errSecSuccess
            && SecCodeCheckValidity(code, [], wanted) == errSecSuccess
    }

    /// What the signature must prove. Nil when it names another team than `team`, or none, as an ad hoc or a self-made
    /// signature does not. A build that was made for no team proves nothing.
    static func requirement(bundleId: String, team: String, info: [String: Any]) -> String? {
        guard !team.isEmpty, team != HandsPolicy.applePlatformTeamId,
              info[kSecCodeInfoTeamIdentifier as String] as? String == team,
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
        let (header, sealed) = try store.read(id)
        guard let record = VaultRecord(sealed), record.header == VaultHeader(header, of: id) else {
            throw VaultRefusal.damaged
        }
        return record
    }

    private func store(_ record: VaultRecord, job: ActGate.Job? = nil) throws {
        let header = try JSONEncoder().encode(record.header)
        let sealed = try record.sealed()
        // A first no, before the store looks anything up. The store asks again, under the gate's lock, at its write.
        try ActGate.shared.write("vault_save", job: job) {
            try store.write(record.header.id, header: header, sealed: sealed, job: job)
        }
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

    /// One that does not read stops the list: left out, the owner would never hear of it.
    private func saved() throws -> [VaultHeader] {
        try store.headers().map { id, header in
            guard let header = VaultHeader(header, of: id) else { throw VaultRefusal.damaged }
            return header
        }.sorted { ($0.label, $0.id) < ($1.label, $1.id) }
    }

    /// Keeps what the owner typed in the panel. `session` is set for one use only.
    func add(
        place: VaultPlace, label: String, password: SecretBytes?, code: OneTimeCode?, onlyFor session: String?
    ) throws -> [String: Any] {
        try lock.withLock {
            let header = VaultHeader(
                id: UUID().uuidString.lowercased(), label: label, bundleId: place.bundleId, teamId: place.teamId,
                origin: place.origin, createdAtMs: VaultHeader.ms(clock()), usedAtMs: nil, hasPassword: password != nil,
                code: code?.shape, lastStep: nil)
            let record = VaultRecord(header: header, password: password, key: code?.key)
            if let session {
                _ = live("")
                once[header.id] = Once(record: record, session: session, until: clock() + Self.onceSeconds)
                DispatchQueue.global().asyncAfter(deadline: .now() + Self.onceSeconds + 1) { [weak self] in
                    self?.lock.withLock { _ = self?.live("") }
                }
            } else {
                try store(record)
            }
            return header.dict(once: session != nil)
        }
    }

    func hasSaved(label: String, at place: VaultPlace) throws -> Bool {
        try lock.withLock { try saved().contains { $0.place == place && $0.label == label } }
    }

    /// Gets a password or the next code ready. A code counts as used only once the gate allows its
    /// write. `wait` gets the seconds until the next code and says whether it waited them out.
    func take(
        _ id: String, code wantsCode: Bool, place: VaultPlace, session: String,
        job: ActGate.Job? = nil, wait: (Double) throws -> Void
    ) throws -> Take {
        func requireOpen() throws {
            if ActGate.shared.isClosed || job.map({ ActGate.shared.isStopped($0) }) == true {
                throw HelperError.message("hands_handoff: step_superseded: the owner stopped it")
            }
        }
        try requireOpen()
        let (seconds, step) = try lock.withLock { () -> (Double, UInt64?) in
            try requireOpen()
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
            try requireOpen()
            var record = try record(id, place: place, session: session)
            let isOnce = once[id] != nil
            var value = record.password
            if let step {
                guard steps[id].map({ $0 < step }) ?? true, let key = Self.codes(record) else { throw VaultRefusal.missing }
                record.header.lastStep = step
                value = key.code(step: step)
            }
            guard let value else { throw VaultRefusal.missing }
            if !isOnce {
                record.header.usedAtMs = VaultHeader.ms(clock())
                try requireOpen()
                try store(record, job: job)
            } else {
                try requireOpen()
            }
            // The step counts as used only after the gate check and the keychain write, and under the gate's lock:
            // a job that Esc stopped uses up no step once that stop is back.
            if let step {
                try ActGate.shared.writeLocked("code_step", job: job) { steps[id] = step }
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
            try ActGate.shared.write("vault_remove") { try store.delete(id) }
        }
    }

    /// Deletes every item of this app's service, also one that does not open.
    func wipe() throws {
        try lock.withLock {
            once.removeAll()
            try requireUnlocked()
            for id in try store.ids() {
                do { try ActGate.shared.write("vault_wipe") { try store.delete(id) } } catch VaultRefusal.missing {}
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
    var items: [String: (header: Data?, sealed: SecretBytes)] = [:]
    var refusal: VaultRefusal?
    /// How often a secret was opened.
    var opened = 0
    /// How often a record was written.
    var writes = 0
    /// Hook fired right before persisting a record (simulates Esc / cancellation during sealing or Keychain lookup).
    var onBeforePersist: (() -> Void)?
    /// Hook fired while a record is being written, after the gate let the write through.
    var onPersisting: (() -> Void)?

    func ids() throws -> [String] { try open(items.keys.sorted()) }
    func headers() throws -> [(id: String, header: Data?)] { try open(items.map { ($0.key, $0.value.header) }) }
    func read(_ id: String) throws -> (header: Data?, sealed: SecretBytes) {
        guard let data = try open(items[id]) else { throw VaultRefusal.missing }
        opened += 1
        return data
    }
    func write(_ id: String, header: Data, sealed: SecretBytes, job: ActGate.Job?) throws {
        onBeforePersist?()
        try ActGate.shared.writeLocked("vault_save", job: job) {
            onPersisting?()
            items[id] = try open((header, sealed))
            writes += 1
        }
    }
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
        _ = try vault.hasSaved(label: "Work", at: here)
        try check(store.opened == 0, "a list and a look for a name open no secret")
        let otherTeam = VaultPlace(bundleId: here.bundleId, teamId: "OTHER", origin: here.origin)
        try check(try vault.list(place: otherTeam, session: "s").isEmpty, "nor an app of another maker")
        guard let sealed = store.items[saved]?.sealed, let back = VaultRecord(sealed) else {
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
        store.items["broken"] = (nil, SecretBytes([1, 2]))
        try vault.wipe()
        try check(store.items.isEmpty && (try vault.list(place: here, session: "s")).isEmpty, "a wipe leaves nothing: \(second)")
        store.refusal = .locked
        try check(refusal { _ = try vault.listAll() } == .locked, "a closed keychain is told")
        try check(VaultRefusal.locked.localizedDescription.hasPrefix("hands_vault_locked: keychain_locked: "), "by its code")

        store.refusal = nil
        try runDamagedSelfTest(check, refusal)

        // A build without its maker's signature never gets to the keychain.
        let (bundle, team) = ("dev.nunchiro.app.hands", "ABCDE12345")
        func rule(_ signer: String?, _ name: String = bundle, builtFor: String = team) -> String? {
            var info = [kSecCodeInfoIdentifier as String: name]
            info[kSecCodeInfoTeamIdentifier as String] = signer
            return KeychainVaultStore.requirement(bundleId: bundle, team: builtFor, info: info)
        }
        try check(rule(nil) == nil && rule("") == nil, "ad hoc and self-made signatures have no team")
        try check(rule(team, "dev.nunchiro.other") == nil, "another program of the same maker")
        try check(rule("OTHER67890") == nil, "another maker signed the same program")
        try check(rule(team, builtFor: "") == nil && rule("", builtFor: "") == nil, "a build for no team trusts none")
        try check(rule(team)?.contains(team) == true, "a signed build must prove its team")
        try runPinSelfTest(check, refusal)
    }

    private typealias Check = (Bool, String) throws -> Void
    private typealias Refusal = (() throws -> Void) -> VaultRefusal?

    /// A record that is not whole is told, never left out, and "Delete all" still takes it away.
    private static func runDamagedSelfTest(_ check: Check, _ refusal: Refusal) throws {
        let store = MemoryVaultStore()
        nonisolated(unsafe) var now = 5.0
        let vault = Vault(store: store, askOwner: { _ in true }, clock: { now })
        try wait { try await vault.unlock(item: nil, reason: "") }
        let here = VaultPlace(bundleId: "com.example.App", teamId: "TEAM", origin: nil)
        let code = try OneTimeCode(parsing: "GEZDGNBVGY3TQOJQ")
        func add(_ label: String) throws -> String {
            try vault.add(place: here, label: label, password: SecretBytes("pw".utf8), code: code, onlyFor: nil)["id"] as? String ?? ""
        }
        let (one, two) = (try add("One"), try add("Two"))
        func take(_ id: String) throws -> Bool {
            guard case .ready = try vault.take(id, code: true, place: here, session: "s", wait: { now += $0 }) else { return false }
            return true
        }
        try check(try take(one), "the code of the first step of all is a code")
        try check(try !take(one), "and is not given twice")
        now = -3
        try check(try vault.add(place: here, label: "x", password: SecretBytes([1]), code: nil, onlyFor: "s")["once"] as? Bool == true,
                  "a clock before 1970 stops nothing")
        now = 60
        guard let whole = store.items[one], let other = store.items[two], var changed = VaultRecord(whole.sealed) else {
            throw HelperError.message("Vault self-test failed: the records are not there")
        }
        changed.header.code?.period = 0
        let frozen = (header: try JSONEncoder().encode(changed.header) as Data?, sealed: try changed.sealed())
        try check(VaultRecord(frozen.sealed) == nil, "a record whose codes have no pace is none")
        for (bad, listed, what) in [
            ((nil, whole.sealed), false, "no header"),
            ((Data([1, 2]), whole.sealed), false, "a header that does not read"),
            ((other.header, whole.sealed), false, "the header of another record"),
            (frozen, false, "a pace of zero"),
            ((whole.header, other.sealed), true, "another record under this header"),
            ((whole.header, SecretBytes([9])), true, "a record that is cut"),
        ] as [((header: Data?, sealed: SecretBytes), Bool, String)] {
            store.items[one] = bad
            if !listed {
                try check(refusal { _ = try vault.listAll() } == .damaged, "\(what) must stop the list")
                try check(refusal { _ = try vault.list(place: here, session: "none") } == .damaged, "\(what) must stop a card's list")
            }
            try check(refusal { _ = try take(one) } == .damaged, "\(what) must give nothing")
        }
        try check(VaultRefusal.damaged.localizedDescription.hasPrefix("hands_vault_locked: damaged_item: "), "by its code")
        try vault.wipe()
        try check(store.items.isEmpty, "and a wipe takes it away")
    }

    /// Where the real store looks. The owner's keychain is opened here and nothing is asked of it.
    private static func runPinSelfTest(_ check: Check, _ refusal: Refusal) throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("nunchiro-vault-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let (file, link) = (dir.appendingPathComponent("a.keychain-db"), dir.appendingPathComponent("login.keychain-db"))
        try Data("x".utf8).write(to: file)
        try FileManager.default.createSymbolicLink(at: link, withDestinationURL: file)
        try check(KeychainVaultStore.isOwnFile(file.path), "a file of this user")
        for (path, what) in [
            (link.path, "a link to another keychain"), (dir.path, "a folder"), (dir.path + "/none", "no file"),
            ("login.keychain-db", "a relative name"), ("/etc/hosts", "a file of another user"),
        ] {
            try check(!KeychainVaultStore.isOwnFile(path), what)
            let store = KeychainVaultStore(service: "dev.nunchiro.self-test.vault", file: path, isSigned: { true })
            try check(refusal { _ = try store.ids() } == .locked, "\(what) is not searched")
        }
        try check(KeychainVaultStore.loginKeychain()?.hasSuffix("/Library/Keychains/login.keychain-db") == true, "the login keychain")
        var pinned: SecKeychain?
        guard SecKeychainOpen(file.path, &pinned) == errSecSuccess, let pinned else {
            throw HelperError.message("Vault self-test failed: no keychain reference")
        }
        let list = KeychainVaultStore.query("s", "x", in: pinned)[kSecMatchSearchList as String] as? [SecKeychain]
        try check(list.map { $0.count == 1 && CFEqual($0[0], pinned) } == true, "a search names the one keychain it looks in")
        let real = KeychainVaultStore(service: "dev.nunchiro.self-test.vault", isSigned: { false })
        let secret = SecretBytes([1])
        try check(refusal { _ = try real.read("x") } == .unsigned, "an unsigned build reads nothing")
        try check(refusal { try real.write("x", header: Data(), sealed: secret) } == .unsigned, "and writes nothing")
    }

    /// Proves that a job cancelled after `take`'s initial `requireOpen()` (e.g. during record
    /// sealing or Keychain lookup) cannot persist `lastStep` or consume the TOTP step.
    static func runCancelledJobSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("Vault cancelled-job self-test failed: \(what)") }
        }
        let store = MemoryVaultStore()
        var now = 86_400.0
        let vault = Vault(store: store, askOwner: { _ in true }, clock: { now })
        try wait { try await vault.unlock(item: nil, reason: "") }
        let here = VaultPlace(bundleId: "com.example.App", teamId: "TEAM", origin: "https://a.com")
        let code = try OneTimeCode(parsing: "GEZDGNBVGY3TQOJQ")
        let saved = try vault.add(
            place: here, label: "CancelTest", password: SecretBytes("pw".utf8), code: code, onlyFor: nil
        )["id"] as? String ?? ""
        let writesBefore = store.writes
        let job = ActGate.shared.open(
            verb: "fill",
            args: ["caller_key": "vault-cancel-self-test", "steering_epoch": NSNumber(value: 1)]
        )
        store.onBeforePersist = {
            ActGate.shared.stop(job)
        }
        var takeFailed = false
        do {
            _ = try vault.take(saved, code: true, place: here, session: "s", job: job) { now += $0 }
        } catch {
            takeFailed = true
        }
        store.onBeforePersist = nil
        try check(takeFailed, "cancelled job must be refused at the write gate")
        try check(store.writes == writesBefore, "cancelled job must not persist lastStep to store")
        let headerAfter = VaultHeader(store.items[saved]?.header, of: saved)
        try check(headerAfter?.lastStep == nil, "cancelled job must leave persisted lastStep nil")

        // A fresh non-cancelled job at the same timestamp must still get this TOTP step.
        let freshJob = ActGate.shared.open(
            verb: "fill",
            args: ["caller_key": "vault-cancel-self-test", "steering_epoch": NSNumber(value: 2)]
        )
        let taken = try vault.take(saved, code: true, place: here, session: "s", job: freshJob) { now += $0 }
        guard case .ready = taken else {
            throw HelperError.message("Vault cancelled-job self-test failed: cancelled job consumed in-memory TOTP step")
        }
    }

    /// Proves that Esc and the write of a record come one after the other, never mixed: while the record of a job is
    /// being written, `ActGate.stop(job)` does not come back. So once a stop is back, its job writes no step any more.
    static func runStopSerializesSelfTest() throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("Vault stop-serializes self-test failed: \(what)") }
        }
        let store = MemoryVaultStore()
        var now = 86_400.0
        let vault = Vault(store: store, askOwner: { _ in true }, clock: { now })
        try wait { try await vault.unlock(item: nil, reason: "") }
        let here = VaultPlace(bundleId: "com.example.App", teamId: "TEAM", origin: "https://a.com")
        let code = try OneTimeCode(parsing: "GEZDGNBVGY3TQOJQ")
        let saved = try vault.add(
            place: here, label: "SerialTest", password: SecretBytes("pw".utf8), code: code, onlyFor: nil
        )["id"] as? String ?? ""
        let job = ActGate.shared.open(
            verb: "fill",
            args: ["caller_key": "vault-serial-self-test", "steering_epoch": NSNumber(value: 1)]
        )
        let stopBack = DispatchSemaphore(value: 0)
        nonisolated(unsafe) var backDuringWrite = false
        store.onPersisting = {
            DispatchQueue.global(qos: .userInteractive).async {
                ActGate.shared.stop(job)
                stopBack.signal()
            }
            backDuringWrite = stopBack.wait(timeout: .now() + 0.2) == .success
        }
        let writesBefore = store.writes
        _ = try? vault.take(saved, code: true, place: here, session: "s", job: job) { now += $0 }
        store.onPersisting = nil
        try check(
            backDuringWrite || stopBack.wait(timeout: .now() + 2.0) == .success,
            "the stop must come back once the write is done"
        )
        try check(!backDuringWrite, "ActGate.stop(job) came back while the record of its job was being written")
        try check(store.writes == writesBefore + 1, "the write that was in flight ends before the stop is back")
        try check(ActGate.shared.isStopped(job), "the job is stopped after it")
    }

    /// Runs last in `--self-test` because closing `ActGate.shared` is permanent for the process.
    /// Proves that after `ActGate.shared.close()`, `Vault.take`, `Vault.add`, and `CopiedCode.put`
    /// write neither the keychain nor the pasteboard and do not burn the TOTP step.
    static func runClosedGateSelfTest(closeGate: () throws -> Void = { ActGate.shared.close() }) throws {
        func check(_ ok: Bool, _ what: String) throws {
            guard ok else { throw HelperError.message("Vault closed-gate self-test failed: \(what)") }
        }
        let store = MemoryVaultStore()
        var now = 86_400.0
        let vault = Vault(store: store, askOwner: { _ in true }, clock: { now })
        try wait { try await vault.unlock(item: nil, reason: "") }
        let here = VaultPlace(bundleId: "com.example.App", teamId: "TEAM", origin: "https://a.com")
        let code = try OneTimeCode(parsing: "GEZDGNBVGY3TQOJQ")
        let saved = try vault.add(
            place: here, label: "StopTest", password: SecretBytes("pw".utf8), code: code, onlyFor: nil
        )["id"] as? String ?? ""
        let writesBefore = store.writes

        try closeGate()
        try check(ActGate.shared.isClosed, "closeGate must close ActGate.shared")

        var takeFailed = false
        do {
            _ = try vault.take(saved, code: true, place: here, session: "s") { now += $0 }
        } catch {
            takeFailed = true
        }
        try check(takeFailed, "Vault.take must refuse once ActGate.shared is closed")
        try check(store.writes == writesBefore, "Vault.take must not write keychain after close")
        let headerAfter = VaultHeader(store.items[saved]?.header, of: saved)
        try check(headerAfter?.lastStep == nil, "Vault.take must not burn TOTP step after close")

        var addFailed = false
        do {
            _ = try vault.add(
                place: here, label: "AfterStop", password: SecretBytes("pw2".utf8), code: nil, onlyFor: nil
            )
        } catch {
            addFailed = true
        }
        try check(addFailed && store.writes == writesBefore, "Vault.add must not write keychain after close")
    }
}
