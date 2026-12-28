import Foundation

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
