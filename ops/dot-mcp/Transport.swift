import Foundation
import Security
import Darwin

let profileOrigin = URL(string: issuer)!
let resource = issuer + "/mcp"
let protocolVersion = "2025-11-25"
enum EnrollmentInput: Error { case terminal, confirmation, invitation, cancelled, alreadyRegistered, noRegistration }
enum RegistrationResponse: Error { case denied(Int, String?) }
enum Fail: Error { case enrollmentUnconfirmed, invalid, keychain(OSStatus), http(Int), denied, unsupported, rejected(String) }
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
func validSecret(_ data: Data) -> Bool { validOpaque(data,"cpk_") }
func validOpaque(_ data:Data,_ prefix:String)->Bool {
    data.count == 47 && data.starts(with:Data(prefix.utf8)) && data.dropFirst(4).allSatisfy { (65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 95 }
}
func exactClient(_ text:String)->Bool { UUID(uuidString:text)?.uuidString.lowercased()==text && text.utf8.count==36 }
// readpassphrase sets terminal mode before printing the prompt and restores it on return.
private func terminalLine(_ prompt:String, publicInput:Bool = false) throws -> Data {
    var bytes=[CChar](repeating:0,count:513)
    defer {bytes.withUnsafeMutableBytes{ p in if let b=p.baseAddress {_=memset_s(b,p.count,0,p.count)} }}
    guard readpassphrase(prompt,&bytes,bytes.count,RPP_REQUIRE_TTY | (publicInput ? RPP_ECHO_ON : 0)) != nil else {throw EnrollmentInput.cancelled}
    return Data(bytes.prefix(strnlen(bytes,bytes.count)).map{UInt8(bitPattern:$0)})
}
func enroll(_ rebind:Bool) async throws {
    guard isatty(STDIN_FILENO)==1,isatty(STDERR_FILENO)==1 else {throw EnrollmentInput.terminal}
    let prior=try registeredClient()
    guard rebind == (prior != nil) else {throw prior == nil ? EnrollmentInput.noRegistration : EnrollmentInput.alreadyRegistered}
    let verb=prior == nil ? "REGISTER" : "REPLACE"
    let confirm=prior.map{verb+" "+$0} ?? verb
    fputs("仅使用发给「小O」的邀请。提交邀请才会完成登记；Ctrl-C 可取消。\n",stderr)
    let typed=try terminalLine("1/2 确认指令（可见；此处不要粘贴邀请）。请输入 "+confirm+" 并回车：",publicInput:true)
    let words=String(decoding:typed,as:UTF8.self).split{ $0 == " " || $0 == "\t" }
    guard typed.count < 512,typed.allSatisfy({ $0 < 128 }),
          words.count == (prior == nil ? 1 : 2),words.first?.uppercased()==verb,
          prior == nil || words.last.map(String.init)==prior else {throw EnrollmentInput.confirmation}
    var ticket=try terminalLine("2/2 粘贴专属小O的完整邀请链接并回车（为保护邀请，不回显）：")
    defer {ticket.resetBytes(in:0..<ticket.count)}
    let prefix=Data((issuer+"/connect#invite=").utf8)
    guard ticket.starts(with:prefix) else {throw EnrollmentInput.invitation}
    var raw=Data(ticket.dropFirst(prefix.count)); defer {raw.resetBytes(in:0..<raw.count)}
    guard validOpaque(raw,"cpi_") else {throw EnrollmentInput.invitation}
    let s=session();defer{s.invalidateAndCancel()}
    var q=URLRequest(url:URL(string:issuer+"/api/clients/register")!)
    q.httpMethod="POST";q.setValue("application/json",forHTTPHeaderField:"Content-Type");q.setValue(issuer,forHTTPHeaderField:"Origin")
    q.httpBody=try JSONSerialization.data(withJSONObject:["invitation":String(decoding:raw,as:UTF8.self),"name":"小O Dot","version":"3"])
    do {
    let (bytes,res)=try await exchange(s,q,max:16_384,startBudget:.seconds(8))
    guard res.statusCode==201 else {
        let id=res.value(forHTTPHeaderField:"X-Request-ID")
        throw RegistrationResponse.denied(res.statusCode,id.flatMap{UUID(uuidString:$0)?.uuidString})
    }
    let out=try json(bytes)
    guard out["mcp_url"] as? String==resource,let id=out["client_id"] as? String,exactClient(id),id != prior,let key=out["key"] as? Obj,key["client_id"] as? String==id,let kid=key["id"] as? String,exactClient(kid),let secret=key["access_key"] as? String,validSecret(Data(secret.utf8)) else {throw Fail.invalid}
    fputs("服务端登记号："+id+"。若此后验证或保存失败，请在管理工作台撤销这条登记后，用新邀请重试。\n",stderr)
    _=try await discover(s,secret)
    try persistCredential(id,Data(secret.utf8),replacing:prior)
    } catch let refused as RegistrationResponse {throw refused}
    catch {throw Fail.enrollmentUnconfirmed}
    print("已校验 MCP，登记号与凭据已共同存入本机钥匙串。未变更项目权限；重新登记后请按需撤销旧登记。")
}
func session() -> URLSession {
    let c = URLSessionConfiguration.ephemeral
    c.httpCookieStorage = nil; c.urlCache = nil; c.urlCredentialStorage = nil
    c.requestCachePolicy = .reloadIgnoringLocalCacheData
    c.timeoutIntervalForRequest = 15; c.timeoutIntervalForResource = 20
    return URLSession(configuration: c, delegate: NoRedirect(), delegateQueue: nil)
}
func exchange(_ s: URLSession, _ q: URLRequest, max: Int = 4_194_304, startBudget: DispatchTimeInterval? = nil) async throws -> (Data,HTTPURLResponse) {
    guard let u=q.url, q.httpMethod=="POST", u.scheme=="https", u.host==profileOrigin.host, u.port==profileOrigin.port, (u == URL(string:resource)! || u == URL(string:issuer+"/api/clients/register")!), u.query==nil, u.fragment==nil, u.user==nil, u.password==nil else { throw Fail.invalid }
    guard let transport = s.delegate as? NoRedirect, max > 0 else { throw Fail.invalid }
    return try await transport.bounded(s, q, cap: max, startBudget: startBudget)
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


