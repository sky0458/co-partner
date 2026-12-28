// Real Darwin descriptor/ACL probe. All changes are to synthetic private mktemp inodes.
import Foundation
import Darwin

private enum ProbeError: Error {
    case unexpectedSuccess(UInt)
    case invariant(UInt)
    case wrongCode(UInt, PrivateResultFailure, PrivateResultFailure)
}
private func denied(_ expected: PrivateResultFailure, line: UInt = #line, _ test: () throws -> Void) throws {
    do { try test() } catch let reason as PrivateResultFailure {
        guard reason == expected else { throw ProbeError.wrongCode(line, expected, reason) }
        return
    }
    throw ProbeError.unexpectedSuccess(line)
}
private func require(_ condition: Bool, line: UInt = #line) throws {
    if !condition { throw ProbeError.invariant(line) }
}

@main struct PathProbe {
    static func main() throws {
        let args = Array(CommandLine.arguments.dropFirst()), fm = FileManager.default
        try require(args.count == 2)
        let root = args[0], tmp = args[1]
        // These are the physical paths obtained by the test harness from real
        // Darwin user TMPDIR and a literal /tmp mktemp directory, not fabricated aliases.
        try require(root.hasPrefix("/private/var/") && tmp.hasPrefix("/private/tmp/"))
        for privateDir in [root, tmp] {
            let alias = String(privateDir.dropFirst("/private".count))
            let result = try PrivateResult(path: alias + "/ok")
            try require(!fm.fileExists(atPath: privateDir + "/ok"))
            // Same inode and same leaf cannot be reserved under either spelling.
            try denied(.unavailableReservation) { _ = try PrivateResult(path: privateDir + "/ok") }
            try result.store(["test":true])
            let json = try Data(contentsOf: URL(fileURLWithPath: privateDir + "/ok"))
            try require(String(data: json, encoding: .utf8) == #"{"test":true}"#)
            try denied(.unavailableTarget) { _ = try PrivateResult(path: alias + "/ok") }
            let physical = try PrivateResult(path: privateDir + "/physical")
            try physical.store(["test":true])
            try require(try Data(contentsOf: URL(fileURLWithPath: alias + "/physical")) == json)
        }
        // The privileged/shared anchor is not itself a permissible output directory.
        let anchorLeaf = "/cp-probe-" + UUID().uuidString
        try denied(.nonPrivateParent) { _ = try PrivateResult(path: "/tmp" + anchorLeaf) }
        try denied(.nonPrivateParent) { _ = try PrivateResult(path: "/private/tmp" + anchorLeaf) }
        try denied(.nonPrivateParent) { _ = try PrivateResult(path: "/var" + anchorLeaf) }
        try denied(.invalidPath) { _ = try PrivateResult(path: "relative/out") }
        try denied(.invalidPath) { _ = try PrivateResult(path: root + "/../escape") }
        try denied(.invalidPath) { _ = try PrivateResult(path: root + "/./escape") }
        try denied(.invalidPath) { _ = try PrivateResult(path: root + "//empty") }
        try denied(.invalidPath) { _ = try PrivateResult(path: root + "/.CO-PARTNER-PENDING/reserved") }
        let blocked = tmp + "/shared"
        try require(mkdir(blocked, 0o700) == 0 && chmod(blocked, 0o755) == 0)
        try denied(.nonPrivateParent) { _ = try PrivateResult(path: blocked + "/no") }
        try fm.createSymbolicLink(atPath: tmp + "/other-link", withDestinationPath: root)
        try denied(.unsafeParent) { _ = try PrivateResult(path: tmp + "/other-link/no") }
        try denied(.unsafeParent) { _ = try PrivateResult(path: String(tmp.dropFirst("/private".count)) + "/other-link/no") }
        try require(!fm.fileExists(atPath: root + "/no"))
        // Even a dangling target link or empty existing directory forbids publication.
        try fm.createSymbolicLink(atPath: tmp + "/target-link", withDestinationPath: root + "/missing")
        try denied(.unavailableTarget) { _ = try PrivateResult(path: tmp + "/target-link") }
        try require(mkdir(tmp + "/target-dir", 0o700) == 0)
        try denied(.unavailableTarget) { _ = try PrivateResult(path: tmp + "/target-dir") }
        let trapped = tmp + "/trapped"
        try require(mkdir(trapped, 0o700) == 0)
        try fm.createSymbolicLink(atPath: trapped + "/.co-partner-pending", withDestinationPath: root)
        try denied(.unavailableReservation) { _ = try PrivateResult(path: trapped + "/out") }
        try require(!fm.fileExists(atPath: root + "/out"))

        let occupied = tmp + "/occupied", hold = try PrivateResult(path: occupied)
        try Data("keep".utf8).write(to: URL(fileURLWithPath: occupied))
        try denied(.changedReservation) { try hold.store(["test": true]) }
        try require(try Data(contentsOf: URL(fileURLWithPath: occupied)) == Data("keep".utf8))

        let dir = tmp + "/old", moved = tmp + "/moved"
        try require(mkdir(dir, 0o700) == 0)
        let changed = try PrivateResult(path: String(dir.dropFirst("/private".count)) + "/out")
        try fm.moveItem(atPath: dir, toPath: moved)
        try require(mkdir(dir, 0o700) == 0)
        try denied(.changedReservation) { try changed.store(["test":true]) }
        try require(!fm.fileExists(atPath: dir + "/out") && !fm.fileExists(atPath: moved + "/out"))
        let perm = try PrivateResult(path: dir + "/private")
        try require(chmod(dir, 0o755) == 0)
        try denied(.nonPrivateParent) { try perm.store(["test": true]) }
        try require(chmod(dir, 0o700) == 0)
        let linked = try PrivateResult(path: tmp + "/staged-hardlink")
        let staged = tmp + "/.co-partner-pending/staged-hardlink/body"
        try fm.linkItem(atPath: staged, toPath: tmp + "/extra-link")
        try denied(.changedReservation) { try linked.store(["test":true]) }
        try require(!fm.fileExists(atPath: tmp + "/staged-hardlink"))
        let mutable = try PrivateResult(path: tmp + "/staged-mode")
        try require(chmod(tmp + "/.co-partner-pending/staged-mode/body", 0o644) == 0)
        try denied(.changedReservation) { try mutable.store(["test":true]) }
        try require(!fm.fileExists(atPath: tmp + "/staged-mode"))
        // Only synthetic, throwaway inodes are modified by these ACL tests.
        let aclDir = root + "/effective-acl"
        try require(mkdir(aclDir, 0o700) == 0)
        func addACL(_ path: String, _ rights: String) throws {
            let cmd = Process()
            cmd.executableURL = URL(fileURLWithPath: "/bin/chmod")
            cmd.arguments = ["+a", rights, path]
            try cmd.run(); cmd.waitUntilExit(); try require(cmd.terminationStatus == 0)
        }
        try addACL(aclDir, "everyone allow list,search,file_inherit,directory_inherit")
        try denied(.nonPrivateParent) { _ = try PrivateResult(path: aclDir + "/no") }
        let child = aclDir + "/inherits"
        try require(mkdir(child, 0o700) == 0)
        try denied(.nonPrivateParent) { _ = try PrivateResult(path: child + "/no") }
        let fileACL = try PrivateResult(path: root + "/no-acl-leak")
        try addACL(root + "/.co-partner-pending/no-acl-leak/body", "everyone allow read")
        try denied(.changedReservation) { try fileACL.store(["test": true]) }
        try require(!fm.fileExists(atPath: root + "/no-acl-leak"))
        print("PASS: real /tmp, /private/tmp, standard /var TMPDIR and /private/var aliases, exclusive inode reservations; all path, ACL, mode and race negatives")
    }
}
