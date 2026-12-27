// Runs only in hosted macOS CI on a fresh private fixture directory.
import Foundation
import Darwin

private enum ProbeError: Error { case unexpectedSuccess, invariant }
private func denied(_ test: () throws -> Void) throws {
    do { try test() } catch Fail.denied { return }
    throw ProbeError.unexpectedSuccess
}
private func require(_ condition: Bool) throws { if !condition { throw ProbeError.invariant } }

@main struct PathProbe {
    static func main() throws {
        let root = CommandLine.arguments[1], fm = FileManager.default
        // The fixture supplies the actual physical root, not a Foundation URL spelling.
        try require(root.hasPrefix("/private/var/"))
        let alias = String(root.dropFirst("/private".count))
        let result = try PrivateResult(path: alias + "/ok")
        try require(!fm.fileExists(atPath: root + "/ok"))
        try denied { _ = try PrivateResult(path: root + "/ok") }
        try result.store(["test":true])
        let json = try Data(contentsOf: URL(fileURLWithPath: root + "/ok"))
        try require(String(data: json, encoding: .utf8) == #"{"test":true}"#)
        try denied { _ = try PrivateResult(path: root + "/ok") }
        try denied { _ = try PrivateResult(path: root + "/../escape") }
        try denied { _ = try PrivateResult(path: root + "//empty") }
        try denied { _ = try PrivateResult(path: root + "/.co-partner-pending/reserved") }
        let blocked = root + "/shared"
        try require(mkdir(blocked, 0o700) == 0 && chmod(blocked, 0o755) == 0)
        try denied { _ = try PrivateResult(path: blocked + "/no") }
        try fm.createSymbolicLink(atPath: root + "/other-link", withDestinationPath: root)
        try denied { _ = try PrivateResult(path: root + "/other-link/no") }

        let occupied = root + "/occupied", hold = try PrivateResult(path: occupied)
        try Data("keep".utf8).write(to: URL(fileURLWithPath: occupied))
        try denied { try hold.store(["test": true]) }
        try require(try Data(contentsOf: URL(fileURLWithPath: occupied)) == Data("keep".utf8))

        let dir = root + "/old", moved = root + "/moved"
        try require(mkdir(dir, 0o700) == 0)
        let changed = try PrivateResult(path: dir + "/out")
        try fm.moveItem(atPath: dir, toPath: moved)
        try require(mkdir(dir, 0o700) == 0)
        try denied { try changed.store(["test":true]) }
        try require(!fm.fileExists(atPath: dir + "/out") && !fm.fileExists(atPath: moved + "/out"))
        let perm = try PrivateResult(path: dir + "/private")
        try require(chmod(dir, 0o755) == 0)
        try denied { try perm.store(["test": true]) }
        try require(chmod(dir, 0o700) == 0)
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
        try denied { _ = try PrivateResult(path: aclDir + "/no") }
        let child = aclDir + "/inherits"
        try require(mkdir(child, 0o700) == 0)
        try denied { _ = try PrivateResult(path: child + "/no") }
        let fileACL = try PrivateResult(path: root + "/no-acl-leak")
        try addACL(root + "/.co-partner-pending/no-acl-leak/body", "everyone allow read")
        try denied { try fileACL.store(["test": true]) }
        try require(!fm.fileExists(atPath: root + "/no-acl-leak"))
        print("PASS: extended ACL refused on parent, inherited directory and staged result")
        print("PASS: system alias and physical path, existing entry, private ownership/mode, reservation conflicts, directory and permission changes; atomic no-clobber")
    }
}

