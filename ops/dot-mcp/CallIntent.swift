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
    func fingerprint(expires: Int) -> String {
        var h = SHA256()
        for value in ["co-partner.dot.manual.v1",issuer,resource,clientID,protocolVersion,String(expires)] {
            h.update(data: Data(value.utf8)); h.update(data: Data([0]))
        }
        h.update(data: raw)
        return h.finalize().map { String(format:"%02x", $0) }.joined()
    }
    func preview(now: Int) throws -> Obj {
        guard !isRead else { throw Fail.denied }
        let end = now + 900
        var out:Obj = ["tool": name, "expires_unix": end, "intent_sha256": fingerprint(expires:end),
                       "identity":"SERVICE","issuer":issuer,"client_id":clientID,
                       "destructive":approvedCatalog[name]?["destructive"] as? Bool ?? true,
                       "submitted":false]
        for field in ["project_id","requirement_id","work_item_id","execution_id","run_id"] {
            if let v=arguments[field] as? String, UUID(uuidString:v)?.uuidString.lowercased() == v {out[field]=v}
        }
        return out
    }
    func verifyBinding(expires: Int, digest: String, now: Int) throws {
        guard !isRead, expires > now, expires <= now + 900, digest == fingerprint(expires:expires) else { throw Fail.denied }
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

/// Reserve the result path before a write. Even a lease/fence stays off stdout/file listings.
final class PrivateResult {
    let fd:Int32
    init(path: String) throws {
        let url=URL(fileURLWithPath:path), parent=url.deletingLastPathComponent()
        guard path.hasPrefix("/"), url.standardizedFileURL.path == path, !url.lastPathComponent.isEmpty,
              parent.resolvingSymlinksInPath().path == parent.path else {throw Fail.denied}
        let dir=open(parent.path, O_RDONLY|O_DIRECTORY|O_NOFOLLOW|O_CLOEXEC)
        guard dir >= 0 else {throw Fail.denied}
        defer {close(dir)}
        var st=stat()
        guard fstat(dir,&st)==0, st.st_uid==geteuid(), st.st_mode & 0o077 == 0 else {throw Fail.denied}
        let file=openat(dir,url.lastPathComponent,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC,0o600)
        guard file >= 0 else {throw Fail.denied}
        fd=file
    }
    deinit {close(fd)}
    func store(_ value:Obj) throws {
        let body=try JSONSerialization.data(withJSONObject:value,options:[.sortedKeys])
        try body.withUnsafeBytes { p in
            guard let start=p.baseAddress else {throw Fail.invalid}
            var n=0
            while n<p.count {
                let k=Darwin.write(fd,start.advanced(by:n),p.count-n)
                if k < 0 && errno==EINTR {continue}
                guard k>0 else {throw Fail.invalid}; n+=k
            }
        }
        guard fsync(fd)==0 else {throw Fail.invalid}
    }
}
