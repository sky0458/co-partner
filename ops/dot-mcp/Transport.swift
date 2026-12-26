import Foundation
import Security
import Darwin

let profileOrigin = URL(string: issuer)!
let resource = issuer + "/mcp"
let protocolVersion = "2025-11-25"
enum Fail: Error { case invalid, keychain(OSStatus), http(Int), denied, unsupported, rejected(String) }
typealias Obj = [String: Any]

/// The delegate queue is serial; task registration/removal may also occur on
/// caller threads. A receipt never retains more than its request-specific cap.
enum WireBoundary: String, Error {
    case responseStartDeadline = "response_start_deadline"
    case declaredTooLarge = "declared_response_too_large"
    case bodyTooLarge = "delivered_body_too_large"
}
private final class Receipt {
    let cap: Int
    let done: CheckedContinuation<(Data, HTTPURLResponse), Error>
    var response: HTTPURLResponse?
    var bytes = Data()
    init(_ cap: Int, _ done: CheckedContinuation<(Data, HTTPURLResponse), Error>) {
        self.cap = cap; self.done = done
    }
}
final class NoRedirect: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private var receipts: [ObjectIdentifier: Receipt] = [:]
    private func receipt(_ task: URLSessionTask, remove: Bool = false) -> Receipt? {
        lock.lock(); defer { lock.unlock() }
        let key = ObjectIdentifier(task)
        return remove ? receipts.removeValue(forKey: key) : receipts[key]
    }
    func bounded(_ session: URLSession, _ request: URLRequest, cap: Int, startBudget: DispatchTimeInterval?) async throws -> (Data, HTTPURLResponse) {
        try await withCheckedThrowingContinuation { done in
            let task = session.dataTask(with: request)
            lock.lock(); receipts[ObjectIdentifier(task)] = Receipt(cap, done); lock.unlock()
            // CFNetwork need not expose headers before it delivers any body.
            // Limit that wait separately. A deadline is not evidence of a size violation.
            if let startBudget {
                DispatchQueue.global().asyncAfter(deadline: .now() + startBudget) { [weak self, weak session, weak task] in
                    guard let session else { return }
                    session.delegateQueue.addOperation { [weak self, weak task] in
                        guard let self, let task, let r = self.receipt(task), r.response == nil,
                              self.receipt(task, remove: true) != nil else { return }
                        task.cancel(); r.done.resume(throwing: WireBoundary.responseStartDeadline)
                    }
                }
            }
            task.resume()
        }
    }
    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse,
                    completionHandler: @escaping @Sendable (URLSession.ResponseDisposition) -> Void) {
        guard let r = receipt(dataTask), let http = response as? HTTPURLResponse,
              r.response == nil else {
            completionHandler(.cancel)
            receipt(dataTask, remove: true)?.done.resume(throwing: Fail.invalid)
            return
        }
        let rawLength = http.value(forHTTPHeaderField: "Content-Length")
        if let rawLength, !rawLength.utf8.allSatisfy({ (48...57).contains($0) }) || rawLength.isEmpty {
            completionHandler(.cancel); receipt(dataTask, remove: true)?.done.resume(throwing: Fail.invalid); return
        }
        if http.expectedContentLength > Int64(r.cap) || rawLength.map({ UInt64($0).map { $0 > UInt64(r.cap) } ?? true }) == true {
            completionHandler(.cancel)
            receipt(dataTask, remove: true)?.done.resume(throwing: WireBoundary.declaredTooLarge)
            return
        }
        r.response = http
        completionHandler(.allow)
    }
    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard let r = receipt(dataTask) else { return }
        guard r.response != nil else {
            dataTask.cancel(); receipt(dataTask, remove: true)?.done.resume(throwing: Fail.invalid); return
        }
        guard data.count <= r.cap - r.bytes.count else {
            dataTask.cancel()
            receipt(dataTask, remove: true)?.done.resume(throwing: WireBoundary.bodyTooLarge)
            return
        }
        r.bytes.append(data)
    }
    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        guard let r = receipt(task, remove: true) else { return }
        if let error { r.done.resume(throwing: error) }
        else if let http = r.response { r.done.resume(returning: (r.bytes, http)) }
        else { r.done.resume(throwing: Fail.invalid) }
    }
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) { completionHandler(nil) }
}
func json(_ data: Data) throws -> Obj {
    guard let o = try JSONSerialization.jsonObject(with: data) as? Obj else { throw Fail.invalid }
    return o
}
func emit(_ o: Any) throws {
    let d = try JSONSerialization.data(withJSONObject: o, options: [.sortedKeys])
    FileHandle.standardOutput.write(d); FileHandle.standardOutput.write(Data([10]))
}
func secretQuery() -> [String: Any] {
    [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: keyService, kSecAttrAccount as String: clientID]
}
func validSecret(_ data: Data) -> Bool {
    data.count == 43 && data.allSatisfy { (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 95 }
}
func enroll() throws {
    guard isatty(STDIN_FILENO) == 1, isatty(STDERR_FILENO) == 1 else { throw Fail.denied }
    var query = secretQuery(); query[kSecReturnAttributes as String] = true; query[kSecMatchLimit as String] = kSecMatchLimitOne
    var existing: CFTypeRef?
    let prior = SecItemCopyMatching(query as CFDictionary, &existing)
    guard prior == errSecItemNotFound else { throw Fail.keychain(prior == errSecSuccess ? errSecDuplicateItem : prior) }
    var buffer = [CChar](repeating: 0, count: 257)
    defer { buffer.withUnsafeMutableBytes { ptr in if let b = ptr.baseAddress { _ = memset_s(b, ptr.count, 0, ptr.count) } } }
    guard readpassphrase("粘贴已注册客户端的秘密（不显示，仅存Mac Keychain）：", &buffer, buffer.count, RPP_REQUIRE_TTY) != nil else { throw Fail.denied }
    let n = strnlen(buffer, buffer.count)
    var data = Data(buffer.prefix(n).map { UInt8(bitPattern: $0) })
    defer { data.resetBytes(in: 0..<data.count) }
    guard validSecret(data) else { throw Fail.invalid }
    var add = secretQuery(); add[kSecValueData as String] = data; add[kSecAttrLabel as String] = "Co-Partner Dot OAuth client"
    let rc = SecItemAdd(add as CFDictionary, nil)
    guard rc == errSecSuccess else { throw Fail.keychain(rc) }
    print("已保存在本机Keychain（未显示秘密）；未授权任何额外项目或账号。")
}
func loadSecret() throws -> Data {
    var q = secretQuery(); q[kSecReturnData as String] = true; q[kSecMatchLimit as String] = kSecMatchLimitOne
    var r: CFTypeRef?
    let rc = SecItemCopyMatching(q as CFDictionary, &r)
    guard rc == errSecSuccess, let d = r as? Data, validSecret(d) else { throw Fail.keychain(rc) }
    return d
}
func form(_ pairs: [(String, String)]) -> Data {
    let allowed = CharacterSet(charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~")
    return Data(pairs.map { k,v in "\(k.addingPercentEncoding(withAllowedCharacters: allowed)!)=\(v.addingPercentEncoding(withAllowedCharacters: allowed)!)" }.joined(separator: "&").utf8)
}
func session() -> URLSession {
    let c = URLSessionConfiguration.ephemeral
    c.httpCookieStorage = nil; c.urlCache = nil; c.urlCredentialStorage = nil
    c.requestCachePolicy = .reloadIgnoringLocalCacheData
    c.timeoutIntervalForRequest = 15; c.timeoutIntervalForResource = 20
    return URLSession(configuration: c, delegate: NoRedirect(), delegateQueue: nil)
}
func exchange(_ s: URLSession, _ q: URLRequest, max: Int = 4_194_304, startBudget: DispatchTimeInterval? = nil) async throws -> (Data,HTTPURLResponse) {
    guard let u=q.url, u.scheme=="https", u.host==profileOrigin.host, u.port==profileOrigin.port, u.user==nil, u.password==nil else { throw Fail.invalid }
    guard let transport = s.delegate as? NoRedirect, max > 0 else { throw Fail.invalid }
    return try await transport.bounded(s, q, cap: max, startBudget: startBudget)
}
func metadata(_ s: URLSession) async throws {
    let (pd,pr)=try await exchange(s, URLRequest(url: URL(string: issuer+"/.well-known/oauth-protected-resource/mcp")!))
    guard pr.statusCode==200 else { throw Fail.http(pr.statusCode) }
    let p=try json(pd)
    guard p["resource"] as? String == resource, p["authorization_servers"] as? [String] == [issuer] else { throw Fail.invalid }
    let (ad,ar)=try await exchange(s,URLRequest(url:URL(string:issuer+"/.well-known/oauth-authorization-server")!))
    guard ar.statusCode==200 else { throw Fail.http(ar.statusCode) }
    let a=try json(ad)
    guard a["issuer"] as? String==issuer,a["token_endpoint"] as? String==issuer+"/oauth/token",
          (a["grant_types_supported"] as? [String])?.contains("client_credentials")==true,
          (a["token_endpoint_auth_methods_supported"] as? [String])?.contains("client_secret_basic")==true else { throw Fail.invalid }
}
func token(_ s: URLSession) async throws -> String {
    var secret=try loadSecret()
    defer { secret.resetBytes(in:0..<secret.count) }
    var basic=Data((clientID+":").utf8); basic.append(secret)
    defer { basic.resetBytes(in:0..<basic.count) }
    var q=URLRequest(url:URL(string:issuer+"/oauth/token")!)
    q.httpMethod="POST"; q.setValue("application/x-www-form-urlencoded",forHTTPHeaderField:"Content-Type")
    q.setValue("Basic "+basic.base64EncodedString(),forHTTPHeaderField:"Authorization")
    q.httpBody=form([("grant_type","client_credentials"),("resource",resource),("scope","co-partner:mcp")])
    let (d,r)=try await exchange(s,q,max:16384,startBudget:.seconds(8))
    guard r.statusCode==200 else { throw Fail.http(r.statusCode) }
    let o=try json(d)
    guard let access=o["access_token"] as? String, access.hasPrefix("cpac_"), access.count <= 256,
          o["token_type"] as? String=="Bearer", let expiry=o["expires_in"] as? Int, (1...300).contains(expiry),
          o["scope"] as? String=="co-partner:mcp", o["refresh_token"] == nil || o["refresh_token"] is NSNull
    else { throw Fail.invalid }
    return access
}
func parseRPC(_ d: Data,_ content: String) throws -> Obj {
    if content.lowercased().contains("text/event-stream") {
        guard let text=String(data:d,encoding:.utf8) else { throw Fail.invalid }
        for line in text.components(separatedBy:.newlines) where line.hasPrefix("data:") {
            let payload=line.dropFirst(5).trimmingCharacters(in:.whitespaces)
            if let o=try? json(Data(payload.utf8)), o["jsonrpc"] as? String=="2.0" { return o }
        }
        throw Fail.invalid
    }
    return try json(d)
}
func rpc(_ s: URLSession,_ access:String,_ id:Int?,_ method:String,_ params:Obj?=nil) async throws -> Obj {
    var body:Obj=["jsonrpc":"2.0","method":method]; if let id { body["id"]=id }; if let params { body["params"]=params }
    var q=URLRequest(url: URL(string:resource)!); q.httpMethod="POST"
    q.httpBody=try JSONSerialization.data(withJSONObject:body)
    q.setValue("application/json",forHTTPHeaderField:"Content-Type")
    q.setValue("application/json, text/event-stream",forHTTPHeaderField:"Accept")
    q.setValue(protocolVersion,forHTTPHeaderField:"MCP-Protocol-Version")
    q.setValue("Bearer "+access,forHTTPHeaderField:"Authorization")
    let (d,r)=try await exchange(s,q)
    if id==nil { guard r.statusCode==202 || r.statusCode==204 else { throw Fail.http(r.statusCode) }; return [:] }
    guard r.statusCode==200, r.value(forHTTPHeaderField:"Mcp-Session-Id")==nil else { throw Fail.http(r.statusCode) }
    let o=try parseRPC(d,r.value(forHTTPHeaderField:"Content-Type") ?? "")
    guard o["id"] as? Int==id,o["error"]==nil,let result=o["result"] as? Obj else { throw Fail.invalid }
    return result
}
