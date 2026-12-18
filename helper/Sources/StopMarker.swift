import Darwin
import Foundation

/// The file this helper leaves when the owner stops it (hotkey or menu bar), right before it exits. The core may never
/// hear the notification: it is down, busy, or slower than the exit deadline. It finds this file at its next check and
/// stays stopped (`hands/latch.rs` `MARKER_FILE`, the same name). The file holds the reason word only, no secret.
enum StopMarker {
    static let fileName = "hands-stop.marker"

    /// What `place` did.
    enum Placed: Equatable {
        /// This helper made it: it may take it away again once the core heard the stop.
        case made
        /// One was there already. It is not this helper's to take away.
        case found
        case failed
    }

    /// Call before the core is told: a marker written after the core handled the stop could undo a later Resume.
    @discardableResult
    static func write(homePath: String, reason: String) -> Bool {
        place(homePath: homePath, reason: reason) != .failed
    }

    static func place(homePath: String, reason: String) -> Placed {
        guard (try? HandsAppDelegate.verifySecureHomeDirectory(homePath)) != nil else { return .failed }
        let path = (homePath as NSString).appendingPathComponent(fileName)
        let fd = open(path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)
        guard fd >= 0 else {
            // One that is already there says the same.
            return errno == EEXIST ? .found : .failed
        }
        defer { close(fd) }
        let word = reason == "menu_bar" ? "menu_bar\n" : "hotkey\n"
        // Its presence is the stop, so a failed write or sync still leaves one.
        _ = word.withCString { Darwin.write(fd, $0, strlen($0)) }
        fsync(fd)
        return .made
    }

    /// Pause and Esc leave the marker first and take it away only when the core heard every chat in time and this
    /// helper made it. Otherwise it stays, and the core stops everything at its next look.
    static func stays(_ placed: Placed, heard: Int, of callers: Int) -> Bool {
        !(placed == .made && heard >= callers)
    }

    static func remove(homePath: String) {
        unlink((homePath as NSString).appendingPathComponent(fileName))
    }

    static func runSelfTest() throws {
        let tmp = (NSTemporaryDirectory() as NSString).resolvingSymlinksInPath
        let home = (tmp as NSString).appendingPathComponent("nunchiro-hands-marker-\(UUID().uuidString)")
        guard mkdir(home, 0o700) == 0 else {
            throw HelperError.message("StopMarker self-test failed: no temporary home errno=\(errno)")
        }
        defer { try? FileManager.default.removeItem(atPath: home) }
        // The system's temporary folder resolves to a path with no link in it, as a real home does.
        guard let real = realpath(home, nil) else {
            throw HelperError.message("StopMarker self-test failed: no real path")
        }
        let realHome = String(cString: real)
        free(real)
        let path = (realHome as NSString).appendingPathComponent(fileName)
        guard !stays(.made, heard: 2, of: 2), stays(.made, heard: 1, of: 2), stays(.found, heard: 2, of: 2),
              stays(.failed, heard: 0, of: 1)
        else {
            throw HelperError.message("StopMarker self-test failed: a marker went that the core may not have heard")
        }
        guard place(homePath: realHome, reason: "menu_bar") == .made,
              place(homePath: realHome, reason: "menu_bar") == .found
        else {
            throw HelperError.message("StopMarker self-test failed: the marker was not told apart from an older one")
        }
        remove(homePath: realHome)
        guard write(homePath: realHome, reason: "menu_bar"),
              (try? String(contentsOfFile: path, encoding: .utf8)) == "menu_bar\n",
              write(homePath: realHome, reason: "hotkey")
        else {
            throw HelperError.message("StopMarker self-test failed: the marker was not written")
        }
        var st = stat()
        guard lstat(path, &st) == 0, (st.st_mode & 0o777) == 0o600 else {
            throw HelperError.message("StopMarker self-test failed: the marker is not private")
        }
        chmod(realHome, 0o755)
        unlink(path)
        guard !write(homePath: realHome, reason: "hotkey"), lstat(path, &st) != 0 else {
            throw HelperError.message("StopMarker self-test failed: wrote into a home others can read")
        }
    }
}
