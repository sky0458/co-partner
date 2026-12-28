import Foundation
import CryptoKit
import Darwin

/// Each known server variant is a complete, exact reviewed contract. An unrecognized
/// extra, removed name, or changed authorization/argument shape fails closed.
private func catalogMatches(_ all:[Obj], _ pinned:[String:Obj]) -> Bool {
    guard all.count==pinned.count,
          Set(all.compactMap{$0["name"] as? String})==Set(pinned.keys) else {return false}
    for tool in all {
        guard let n=tool["name"] as? String, let p=pinned[n],
              let a=tool["annotations"] as? Obj, let read=a["readOnlyHint"] as? Bool,
              let risk=a["destructiveHint"] as? Bool, read == (p["read"] as? Bool),
              risk == (p["destructive"] as? Bool), a["idempotentHint"] as? Bool==true,
              let schema=tool["inputSchema"] as? Obj, schema["additionalProperties"] as? Bool==false,
              let props=schema["properties"] as? Obj,
              Set(props.keys)==Set(p["properties"] as? [String] ?? []),
              Set(schema["required"] as? [String] ?? [])==Set(p["required"] as? [String] ?? []),
              tool["outputSchema"] is Obj else {return false}
    }
    return true
}
func discover(_ s:URLSession,_ access:String) async throws -> [Obj] {
    let i=try await rpc(s,access,1,"initialize",["protocolVersion":protocolVersion,"capabilities":[:],"clientInfo":["name":"co-partner-dot-manual","version":"4"]])
    guard i["protocolVersion"] as? String==protocolVersion,
          (i["serverInfo"] as? Obj)?["name"] as? String=="co-partner" else {throw Fail.invalid}
    _=try await rpc(s,access,nil,"notifications/initialized")
    let list=try await rpc(s,access,2,"tools/list")
    guard let all=list["tools"] as? [Obj], list["nextCursor"]==nil,
          [legacyServerCatalog,approvedCatalog,extendedServerCatalog].contains(where:{catalogMatches(all,$0)})
    else {throw Fail.invalid}
    return all
}
/// Only the original approved client tools are callable, even when the exact
/// newer server lists an additional human-Owner command.
private func supportedTools(_ all:[Obj]) -> [Obj] {
    all.filter { tool in
        guard let name=tool["name"] as? String else {return false}
        return approvedCatalog[name] != nil
    }
}
private func ensureAdvertised(_ intent:CallIntent,_ tools:[Obj]) throws {
    guard let t=tools.first(where:{$0["name"] as? String==intent.name}),
          let schema=t["inputSchema"] as? Obj,let props=schema["properties"] as? Obj,
          Set(intent.arguments.keys).isSubset(of:Set(props.keys)),
          Set(schema["required"] as? [String] ?? []).isSubset(of:Set(intent.arguments.keys))
    else {throw Fail.denied}
}

func call(_ s:URLSession,_ access:String,_ intent:CallIntent) async throws -> Obj {
    let result=try await rpc(s,access,3,"tools/call",["name":intent.name,"arguments":intent.arguments])
    guard let err=result["isError"] as? Bool, let out=result["structuredContent"] as? Obj, let ok=out["ok"] as? Bool,
          ok != err else {throw Fail.invalid}
    if err {
        let raw=(out["error"] as? Obj)?["code"] as? String ?? ""
        // Never surface server text, user content, credentials or the response body as diagnostics.
        let safe=["FORBIDDEN","INVALID_ARGUMENT","NOT_FOUND","ALREADY_EXISTS","REVISION_CONFLICT","IDEMPOTENCY_CONFLICT","LIMIT_EXCEEDED","AUTHENTICATION_REQUIRED","INVALID_TRANSITION","PROJECT_DISABLED","REVIEW_INDEPENDENCE_REQUIRED","LEASE_EXPIRED","EXECUTION_REVOKED","STALE_FENCE","EVIDENCE_REQUIRED","RECONCILIATION_REQUIRED","SERVICE_UNAVAILABLE","DB_BUSY"]
        throw Fail.rejected(safe.contains(raw) ? raw : "SERVER_REJECTED")
    }
    return out
}

@main struct Main {
    static func main() async {
        var attempted=false
        do {
            let args=Array(CommandLine.arguments.dropFirst())
            if args==["enroll"] || args==["re-enroll"] {try await enroll(args[0]=="re-enroll");return}
            if args==["self-test"] {
                let sample=Data(#"{"name":"co_partner_project_list","arguments":{}}"#.utf8)
                let check=try CallIntent(sample)
                guard check.isRead, approvedCatalog.count==41, legacyServerCatalog.count==41, extendedServerCatalog.count==42, approvedCatalog[ownerOnlyExtension]==nil, extendedServerCatalog[ownerOnlyExtension] != nil, validSecret(Data(("cpk_"+String(repeating:"A",count:43)).utf8)), !validSecret(Data(repeating:65,count:43)),
                      (try? check.preview(now:0,registration:"00000000-0000-4000-8000-000000000000")) == nil else {throw Fail.invalid}
                print("PASS: local pinned profile, catalog and manual read/write boundary; no network or credentials");return
            }
            let now={ Int(Date().timeIntervalSince1970) }
            var intent:CallIntent?, sink:PrivateResult?, expiration=0, digest="", approvalRef=""
            if args==["plan"] {
                let v=try CallIntent(inputBytes()); guard !v.isRead,let id=try registeredClient() else {throw Fail.denied};try emit(try v.preview(now:now(),registration:id));return
            } else if args==["read"] {
                let value=try CallIntent(inputBytes()); guard value.isRead else {throw Fail.denied}; intent=value
            } else if args.count==8 && args[0]=="apply" && args[1]=="--intent" && args[4]=="--approval-ref" && args[6]=="--result" {
                guard let end=Int(args[3]), (8...128).contains(args[5].utf8.count), args[5].utf8.allSatisfy({(65...90).contains($0) || (97...122).contains($0) || (48...57).contains($0) || [45,46,58,95].contains($0)}) else {throw Fail.invalid}
                let value=try CallIntent(inputBytes()); guard !value.isRead,let id=try registeredClient() else {throw Fail.denied};try value.verifyBinding(expires:end,digest:args[2],now:now(),registration:id)
                expiration=end;digest=args[2];approvalRef=args[5];intent=value;sink=try PrivateResult(path:args[7])
            } else if ![["tools"],["verify"]].contains(args) {throw Fail.unsupported}
            let s=session();defer{s.invalidateAndCancel()}
            var (boundID,data)=try loadCredential(); defer{data.resetBytes(in:0..<data.count)}
            let a=String(decoding:data,as:UTF8.self), all=try await discover(s,a)
            let supported=supportedTools(all)
            if args==["tools"] {try emit(supported);return}
            if args==["verify"] {
                let probe=try CallIntent(Data(#"{"name":"co_partner_project_list","arguments":{}}"#.utf8))
                let p=try await call(s,a,probe)
                guard let items=(p["result"] as? Obj)?["items"] as? [Obj] else {throw Fail.invalid}
                var result:Obj=["initialize":"PASS","tools":supported.count,"read_only":approvedCatalog.values.filter{$0["read"] as? Bool==true}.count,"project_list":"PASS","visible_projects":items.count,"registered_client_id":boundID,"automatic_execution":false]
                // Keep the existing 41-interface report for both older exact catalogs.
                // The expanded server count is separately identified; it is not a grant.
                if all.count != supported.count {
                    result["server_tools"]=all.count
                    result["owner_only_tools"]=[ownerOnlyExtension]
                }
                try emit(result);return
            }
            guard let value=intent else {throw Fail.invalid}
            try ensureAdvertised(value,supported)
            if let privateResult=sink {
                try value.verifyBinding(expires:expiration,digest:digest,now:now(),registration:boundID)
                try privateResult.verifyReservation()
                attempted=true
                let out=try await call(s,a,value)
                try privateResult.store(out)
                try emit(["ok":true,"tool":value.name,"intent_sha256":digest,"approval_ref_sha256":SHA256.hash(data:Data(approvalRef.utf8)).map{String(format:"%02x",$0)}.joined(),"result_saved":true])
            } else {
                guard value.isRead else {throw Fail.denied}
                try emit(try await call(s,a,value))
            }
        } catch let reason as EnrollmentInput {
            let message:String
            switch reason {
            case .terminal: message="请在交互式终端运行 enroll 或 re-enroll。"
            case .confirmation: message="确认指令不匹配。首次登记输入 REGISTER；替换登记须输入提示中的 REPLACE 和原登记号。"
            case .invitation: message="邀请格式不正确。请粘贴管理台复制的完整邀请链接，不是访问密钥。"
            case .cancelled: message="输入已取消。"
            case .alreadyRegistered: message="小O已登记。用 verify 检查连接；仅在需要替换时用 re-enroll。"
            case .noRegistration: message="尚未登记，请用 enroll 首次接入。"
            }
            fputs(message+" 登记请求未发送，本机凭据未更改。\n",stderr);exit(1)
        } catch RegistrationResponse.denied(let status,let requestID) {
            let hint = status==401 ? "请核对邀请是否已过期、用过或撤销。" : status==403 ? "请核对来源和权限。" : "请核对管理台的本次登记记录。"
            let trace = requestID.map { " 请求编号：" + $0 } ?? ""
            let summary = "服务端未确认登记（HTTP \(status)）。\(hint)\(trace) 本机凭据未更改，不自动重试。\n"
            fputs(summary,stderr);exit(1)
        } catch Fail.enrollmentUnconfirmed {fputs("登记请求已发起，邀请可能已消耗；此次未更新本机凭据。请先在管理工作台核对并撤销孤立登记，再生成新邀请。不要自动重试。\n",stderr);exit(1)}
        catch Fail.keychain(let code) {fputs("Keychain status \(code); no credentials printed.\n",stderr);exit(1)}
        catch Fail.rejected(let code) {fputs("Co-Partner rejected this call: \(code).\n",stderr);exit(1)}
        catch let path as PrivateResultFailure { fputs("Private result rejected: \(path.rawValue).\n",stderr); failure(attempted) }
        catch let limit as WireBoundary { fputs("Transport stopped: \(limit.rawValue).\n",stderr); failure(attempted) }
        catch Fail.http(let code) {fputs("HTTP \(code).\n",stderr);failure(attempted)}
        catch {failure(attempted)}
    }
    static func failure(_ attempted:Bool)->Never {
        fputs(attempted ? "Write outcome unconfirmed. Inspect project/audit; keep identical idempotency key. No automatic retry.\n" : "Rejected before mutation. Verify command, request, profile and approval.\n",stderr)
        exit(1)
    }
}

