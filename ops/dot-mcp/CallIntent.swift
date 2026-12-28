import CryptoKit
import Foundation
import Darwin

/// Bound raw request bytes are never echoed: they can contain private text or lease material.
struct CallIntent {
    let raw: Data, name: String, arguments: Obj, isRead: Bool
    init(_ bytes: Data) throws {
        let body = try json(bytes)
        guard bytes.count <= 1_048_576, Set(body.keys) == Set(["name","arguments"]),
              let tool = body["name"] as? String, let args = body["arguments"] as? Obj,
              let spec = approvedCatalog[tool], let read = spec["read"] as? Bool,
              let required = spec["required"] as? [String], let allowed = spec["properties"] as? [String],
              Set(required).isSubset(of: Set(args.keys)), Set(args.keys).isSubset(of: Set(allowed)) else { throw Fail.invalid }
        if !read {
            guard let key = args["idempotency_key"] as? String, (16...128).contains(key.utf8.count),
                  key.utf8.allSatisfy({ (33...126).contains($0) }) else { throw Fail.invalid }
        }
        raw = bytes; name = tool; arguments = args; isRead = read
    }

    /// The digest guards against drift; it is NOT an OAuth grant or a human signature.
    func fingerprint(expires: Int, registration: String) -> String {
        var h = SHA256()
        for value in ["co-partner.dot.access-key.manual.v2",issuer,resource,clientID,registration,protocolVersion,String(expires)] {
            h.update(data: Data(value.utf8)); h.update(data: Data([0]))
        }
        h.update(data: raw)
        return h.finalize().map { String(format:"%02x", $0) }.joined()
    }
    func preview(now: Int, registration: String) throws -> Obj {
        guard !isRead, exactClient(registration) else { throw Fail.denied }
        let end = now + 900
        var out:Obj = ["tool": name, "expires_unix": end, "intent_sha256": fingerprint(expires:end,registration:registration),
                       "identity":"REGISTERED_CLIENT","issuer":issuer,"client_profile":clientID,"registered_client_id":registration,
                       "destructive":approvedCatalog[name]?["destructive"] as? Bool ?? true,
                       "submitted":false]
        for field in ["project_id","requirement_id","work_item_id","execution_id","run_id"] {
            if let v=arguments[field] as? String, UUID(uuidString:v)?.uuidString.lowercased() == v {out[field]=v}
        }
        return out
    }
    func verifyBinding(expires: Int, digest: String, now: Int, registration: String) throws {
        guard !isRead, exactClient(registration), expires > now, expires <= now + 900, digest == fingerprint(expires:expires,registration:registration) else { throw Fail.denied }
    }
}

/// Never allocate an unbounded body just to reject it afterwards.
func inputBytes() throws -> Data {
    var data=Data()
    while let part=try FileHandle.standardInput.read(upToCount:min(65_536,1_048_577-data.count)), !part.isEmpty {
        data.append(part)
        guard data.count <= 1_048_576 else {throw Fail.invalid}
    }
    return data
}

/// Fixed diagnostic codes only: never echo paths, arguments, filesystem names or result bytes.
enum PrivateResultFailure: String, Error {
    case invalidPath = "RESULT_PATH_INVALID"
    case invalidAlias = "RESULT_SYSTEM_ALIAS_INVALID"
    case unsafeAnchor = "RESULT_SYSTEM_ANCHOR_UNSAFE"
    case unsafeParent = "RESULT_PARENT_PATH_UNSAFE"
    case nonPrivateParent = "RESULT_PARENT_NOT_PRIVATE"
    case unavailableTarget = "RESULT_TARGET_UNAVAILABLE"
    case unavailableReservation = "RESULT_RESERVATION_UNAVAILABLE"
    case changedReservation = "RESULT_RESERVATION_CHANGED"
    case storage = "RESULT_STORAGE_FAILED"
    case publication = "RESULT_PUBLICATION_FAILED"
}

/// Open each component relative to its pinned parent. Only the two literal,
/// root-owned macOS top-level aliases (/var and /tmp) have defined equivalents.
/// Never use realpath or follow a supplied symlink, even within a private directory.
private enum ResultPath {
    static let dirFlags = O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC
    // fstatx queries the pinned descriptor, not a second path. On local Darwin
    // filesystems an absent ACL property is meaningful only when extended
    // security is supported and permissions are not enforced by an opaque server.
    static func noExtendedGrants(_ fd: Int32) -> Bool {
        guard fpathconf(fd, _PC_EXTENDED_SECURITY_NP) == 1,
              fpathconf(fd, _PC_AUTH_OPAQUE_NP) == 0, let sec = filesec_init() else { return false }
        defer { filesec_free(sec) }
        var st = stat(), present: Int32 = 0
        guard fstatx_np(fd, &st, sec) == 0, st.st_nlink > 0,
              filesec_query_property(sec, FILESEC_ACL, &present) == 0 else { return false }
        if present == 0 { return true }
        var value: acl_t?
        guard filesec_get_property(sec, FILESEC_ACL, &value) == 0, let acl = value else { return false }
        defer { acl_free(UnsafeMutableRawPointer(acl)) }
        guard acl_valid(acl) == 0 else { return false }
        var ace: acl_entry_t?
        // Darwin returns EINVAL when FIRST_ENTRY does not exist on a valid ACL.
        return acl_get_entry(acl, Int32(ACL_FIRST_ENTRY.rawValue), &ace) == -1 && errno == EINVAL
    }
    static func isPrivate(_ fd: Int32) -> Bool {
        var s = stat()
        return fstat(fd, &s) == 0 && (s.st_mode & S_IFMT) == S_IFDIR &&
            s.st_uid == geteuid() && (s.st_mode & 0o777) == 0o700 && noExtendedGrants(fd)
    }
    static func isSystemDir(_ fd: Int32) -> Bool {
        var s = stat()
        return fstat(fd, &s) == 0 && (s.st_mode & S_IFMT) == S_IFDIR &&
            s.st_uid == 0 && (s.st_mode & 0o022) == 0
    }
    static func sameDirectory(_ a: Int32, _ b: Int32) -> Bool {
        var x = stat(), y = stat()
        return fstat(a, &x) == 0 && fstat(b, &y) == 0 &&
            x.st_dev == y.st_dev && x.st_ino == y.st_ino
    }
    static func names(_ dir: Int32, _ name: String, _ opened: Int32) -> Bool {
        var entry = stat(), inode = stat()
        return fstatat(dir, name, &entry, AT_SYMLINK_NOFOLLOW) == 0 && fstat(opened, &inode) == 0 &&
            entry.st_dev == inode.st_dev && entry.st_ino == inode.st_ino
    }
    static func components(_ path: String) throws -> [String] {
        guard path.hasPrefix("/"), !path.utf8.contains(0) else { throw PrivateResultFailure.invalidPath }
        let parts = path.dropFirst().split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard parts.count >= 2, parts.allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." }) else {
            throw PrivateResultFailure.invalidPath
        }
        return parts
    }

    /// /private/tmp is an intentionally shared system anchor, not a private
    /// destination. It must be root-owned, sticky and exactly the normal 1777
    /// directory; reject inherited ACL grants or opaque filesystem security.
    static func isSystemTmp(_ fd: Int32) -> Bool {
        var s = stat()
        return fstat(fd, &s) == 0 && (s.st_mode & S_IFMT) == S_IFDIR &&
            s.st_uid == 0 && (s.st_mode & 0o7777) == 0o1777 && noExtendedGrants(fd)
    }

    /// Validate only a literal, conventional system alias in the pinned root.
    /// Checking the target text permits no arbitrary equivalent normalization;
    /// the actual path is opened below without following this link.
    static func verifyAlias(_ root: Int32, _ alias: String) throws {
        var before = stat(), after = stat(), bytes = [CChar](repeating: 0, count: 64)
        guard isSystemDir(root),
              fstatat(root, alias, &before, AT_SYMLINK_NOFOLLOW) == 0,
              (before.st_mode & S_IFMT) == S_IFLNK, before.st_uid == 0 else {
            throw PrivateResultFailure.invalidAlias
        }
        let capacity = bytes.count
        let n = readlinkat(root, alias, &bytes, capacity)
        guard n > 0, n < bytes.count else { throw PrivateResultFailure.invalidAlias }
        let target = bytes.prefix(n).map { UInt8(bitPattern: $0) }
        guard target == Array("private/\(alias)".utf8) || target == Array("/private/\(alias)".utf8),
              fstatat(root, alias, &after, AT_SYMLINK_NOFOLLOW) == 0,
              (after.st_mode & S_IFMT) == S_IFLNK, after.st_uid == 0,
              before.st_dev == after.st_dev, before.st_ino == after.st_ino else {
            throw PrivateResultFailure.invalidAlias
        }
    }

    static func openParent(_ parts: [String]) throws -> Int32 {
        var steps = Array(parts.dropLast())
        var fd = open("/", dirFlags)
        guard fd >= 0 else { throw PrivateResultFailure.unsafeParent }
        do {
            // The canonical and aliased spellings share exactly the same
            // security checks after the narrowly verified system alias.
            var anchor: String?
            if let first = steps.first, ["var", "tmp"].contains(first) {
                try verifyAlias(fd, first)
                steps.replaceSubrange(0..<1, with: ["private", first])
                anchor = first
            } else if steps.count >= 2, steps[0] == "private", ["var", "tmp"].contains(steps[1]) {
                anchor = steps[1]
            }
            if anchor != nil && !isSystemDir(fd) { throw PrivateResultFailure.unsafeAnchor }
            for (index, step) in steps.enumerated() {
                let next = openat(fd, step, dirFlags, 0)
                guard next >= 0 else { throw PrivateResultFailure.unsafeParent }
                close(fd); fd = next
                if anchor != nil, index == 0 && !isSystemDir(fd) {
                    throw PrivateResultFailure.unsafeAnchor
                } else if let anchor, index == 1, !(anchor == "tmp" ? isSystemTmp(fd) : isSystemDir(fd)) {
                    throw PrivateResultFailure.unsafeAnchor
                }
            }
            // The system anchor itself can never receive a result: the actual
            // last parent must be a private caller-owned 0700 directory.
            guard isPrivate(fd) else { throw PrivateResultFailure.nonPrivateParent }
            return fd
        } catch { close(fd); throw error }
    }
}

/// Reserve one result name before the RPC without exposing an empty or partially
/// written result. Staging uses the same filesystem's naming rules (including case).
final class PrivateResult {
    private static let reservations = ".co-partner-pending"
    private let parts: [String]
    private let parent, pending, held, body: Int32
    private let leaf: String
    private var published = false

    init(path: String) throws {
        let parts = try ResultPath.components(path)
        let leaf = parts[parts.count - 1]
        guard !parts.contains(where: { $0.caseInsensitiveCompare(Self.reservations) == .orderedSame }) else {
            throw PrivateResultFailure.invalidPath
        }
        let parent = try ResultPath.openParent(parts)
        var pending: Int32 = -1, held: Int32 = -1, body: Int32 = -1, reserved = false
        do {
            guard Self.absent(parent, leaf) else { throw PrivateResultFailure.unavailableTarget }
            guard mkdirat(parent, Self.reservations, 0o700) == 0 || errno == EEXIST else {
                throw PrivateResultFailure.unavailableReservation
            }
            pending = openat(parent, Self.reservations, ResultPath.dirFlags, 0)
            guard pending >= 0, ResultPath.isPrivate(pending) else { throw PrivateResultFailure.unavailableReservation }
            guard mkdirat(pending, leaf, 0o700) == 0 else { throw PrivateResultFailure.unavailableReservation }
            reserved = true
            held = openat(pending, leaf, ResultPath.dirFlags, 0)
            guard held >= 0, ResultPath.isPrivate(held) else { throw PrivateResultFailure.unavailableReservation }
            body = openat(held, "body", O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o600)
            guard body >= 0, fchmod(body, 0o600) == 0, ResultPath.noExtendedGrants(body) else {
                throw PrivateResultFailure.unavailableReservation
            }
            guard Self.absent(parent, leaf) else { throw PrivateResultFailure.unavailableTarget }
        } catch {
            // Never clean up a name that no longer refers to our pinned inode.
            if body >= 0 {
                if ResultPath.names(held, "body", body) { unlinkat(held, "body", 0) }
                close(body)
            }
            if held >= 0 {
                if reserved && ResultPath.names(pending, leaf, held) { unlinkat(pending, leaf, AT_REMOVEDIR) }
                close(held)
            }
            if pending >= 0 { close(pending) }
            close(parent); throw error
        }
        self.parts = parts; self.leaf = leaf; self.parent = parent
        self.pending = pending; self.held = held; self.body = body
    }
    deinit {
        if !published && ResultPath.names(held, "body", body) { unlinkat(held, "body", 0) }
        if ResultPath.names(pending, leaf, held) { unlinkat(pending, leaf, AT_REMOVEDIR) }
        close(body); close(held); close(pending); close(parent)
    }
    private static func absent(_ dir: Int32, _ name: String) -> Bool {
        var s = stat()
        return fstatat(dir, name, &s, AT_SYMLINK_NOFOLLOW) == -1 && errno == ENOENT
    }
    /// A renamed or no-longer-private directory is not the approved destination.
    func verifyReservation() throws {
        let current = try ResultPath.openParent(parts)
        defer { close(current) }
        var s = stat()
        guard !published, ResultPath.sameDirectory(parent, current), Self.absent(parent, leaf),
              ResultPath.names(parent, Self.reservations, pending), ResultPath.isPrivate(pending),
              ResultPath.names(pending, leaf, held), ResultPath.isPrivate(held),
              ResultPath.names(held, "body", body), fstat(body, &s) == 0, s.st_uid == geteuid(),
              (s.st_mode & S_IFMT) == S_IFREG, (s.st_mode & 0o777) == 0o600, s.st_nlink == 1, ResultPath.noExtendedGrants(body)
        else { throw PrivateResultFailure.changedReservation }
    }
    func store(_ value: Obj) throws {
        try verifyReservation()
        let data = try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys])
        try data.withUnsafeBytes { p in
            guard let start = p.baseAddress else { throw PrivateResultFailure.storage }
            var offset = 0
            while offset < p.count {
                let n = Darwin.write(body, start.advanced(by: offset), p.count - offset)
                if n < 0 && errno == EINTR { continue }
                guard n > 0 else { throw PrivateResultFailure.storage }; offset += n
            }
        }
        guard fsync(body) == 0 else { throw PrivateResultFailure.storage }
        try verifyReservation()
        // RENAME_EXCL rejects any conflicting entry created after the check.
        guard renameatx_np(held, "body", parent, leaf, UInt32(RENAME_EXCL)) == 0 else { throw PrivateResultFailure.publication }
        published = true
        guard fsync(parent) == 0 else { throw PrivateResultFailure.storage }
    }
}

