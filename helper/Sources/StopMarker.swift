import Darwin
import Foundation

/// The file this helper leaves when the owner stops it (hotkey or menu bar), right before it exits. The core may never
/// hear the notification: it is down, busy, or slower than the exit deadline. It finds this file at its next check and
/// stays stopped (`hands/latch.rs`, which knows these names). The file holds the reason word only, no secret.
///
/// Every stop has a file name of its own, `hands-stop.<nonce>.marker`, and the name appears once, with the whole file
/// behind it, and is never written again. So the core can answer exactly the stops it saw, by their names: a stop that
/// comes while it does so has another name and stays.
enum StopMarker {
    static func fileName(_ nonce: String) -> String { "hands-stop.\(nonce).marker" }

    /// Call before the core is told: a marker written after the core handled the stop could undo a later Resume.
    @discardableResult
    static func write(homePath: String, reason: String, nonce: String = UUID().uuidString.lowercased()) -> Bool {
        guard (try? HandsAppDelegate.verifySecureHomeDirectory(homePath)) != nil else { return false }
        let home = homePath as NSString
        // No marker's name: the core does not see the file before it is whole.
        let draft = home.appendingPathComponent(".hands-stop.\(nonce).tmp")
        let fd = open(draft, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)
        guard fd >= 0 else { return false }
        let word = reason == "menu_bar" ? "menu_bar\n" : "hotkey\n"
        // Its presence is the stop, so a failed write or sync still leaves one.
        _ = word.withCString { Darwin.write(fd, $0, strlen($0)) }
        fsync(fd)
        close(fd)
        let path = home.appendingPathComponent(fileName(nonce))
        // Never over a marker that is there: the core may be answering that one now. A volume that cannot say
        // "only if new" gets the plain rename, and the nonce alone keeps the name new.
        var moved = renamex_np(draft, path, UInt32(RENAME_EXCL)) == 0
        if !moved && errno == ENOTSUP { moved = rename(draft, path) == 0 }
        guard moved else {
            unlink(draft)
            return false
        }
        // The new name is on disk too before the process ends.
        let dir = open(homePath, O_RDONLY | O_DIRECTORY | O_CLOEXEC)
        if dir >= 0 {
            fsync(dir)
            close(dir)
        }
        return true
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
        func names() -> [String] {
            ((try? FileManager.default.contentsOfDirectory(atPath: realHome)) ?? []).sorted()
        }
        func path(_ nonce: String) -> String { (realHome as NSString).appendingPathComponent(fileName(nonce)) }
        guard write(homePath: realHome, reason: "menu_bar", nonce: "0a1b"),
              (try? String(contentsOfFile: path("0a1b"), encoding: .utf8)) == "menu_bar\n",
              write(homePath: realHome, reason: "hotkey", nonce: "2c3d"),
              (try? String(contentsOfFile: path("2c3d"), encoding: .utf8)) == "hotkey\n"
        else {
            throw HelperError.message("StopMarker self-test failed: the marker was not written")
        }
        // Each stop leaves a marker of its own, and nothing else: no file that is still being written.
        guard names() == [fileName("0a1b"), fileName("2c3d")] else {
            throw HelperError.message("StopMarker self-test failed: the home holds \(names())")
        }
        guard write(homePath: realHome, reason: "hotkey"), write(homePath: realHome, reason: "hotkey"), names().count == 4 else {
            throw HelperError.message("StopMarker self-test failed: two stops did not leave two markers")
        }
        var st = stat()
        guard lstat(path("0a1b"), &st) == 0, (st.st_mode & 0o777) == 0o600 else {
            throw HelperError.message("StopMarker self-test failed: the marker is not private")
        }
        // A name that is taken is never written again: the stop it stands for may be answered at this moment.
        guard !write(homePath: realHome, reason: "hotkey", nonce: "0a1b"),
              (try? String(contentsOfFile: path("0a1b"), encoding: .utf8)) == "menu_bar\n", names().count == 4
        else {
            throw HelperError.message("StopMarker self-test failed: a marker was written a second time")
        }
        chmod(realHome, 0o755)
        for name in names() { unlink((realHome as NSString).appendingPathComponent(name)) }
        guard !write(homePath: realHome, reason: "hotkey"), names().isEmpty else {
            throw HelperError.message("StopMarker self-test failed: wrote into a home others can read")
        }
    }
}
