import Foundation
import Security
func secretQuery() -> [String:Any] {
    [kSecClass as String:kSecClassGenericPassword,kSecAttrService as String:keyService,kSecAttrAccount as String:clientID]
}
// The generic attribute stores the public server-issued registration ID; fetch it without requesting secret data.
func registeredClient() throws -> String? {
    var q=secretQuery();q[kSecReturnAttributes as String]=true;q[kSecMatchLimit as String]=kSecMatchLimitOne
    var result:CFTypeRef?;let rc=SecItemCopyMatching(q as CFDictionary,&result)
    if rc==errSecItemNotFound {return nil}; guard rc==errSecSuccess else {throw Fail.keychain(rc)}
    guard let attrs=result as? [String:Any],let b=attrs[kSecAttrGeneric as String] as? Data,let id=String(data:b,encoding:.utf8),exactClient(id) else {throw Fail.invalid}
    return id
}
func loadCredential() throws -> (String,Data) {
    var q=secretQuery();q[kSecReturnAttributes as String]=true;q[kSecReturnData as String]=true;q[kSecMatchLimit as String]=kSecMatchLimitOne
    var result:CFTypeRef?;let rc=SecItemCopyMatching(q as CFDictionary,&result)
    guard rc==errSecSuccess else {throw Fail.keychain(rc)}
    guard let attrs=result as? [String:Any],let b=attrs[kSecAttrGeneric as String] as? Data,let id=String(data:b,encoding:.utf8),exactClient(id),let data=attrs[kSecValueData as String] as? Data,validSecret(data) else {throw Fail.invalid}
    return (id,data)
}
func persistCredential(_ id:String,_ key:Data,replacing old:String?) throws {
    let attr:[String:Any]=[kSecAttrGeneric as String:Data(id.utf8),kSecValueData as String:key,kSecAttrLabel as String:"Co-Partner Dot: registered Access Key"]
    var q=secretQuery();let rc:OSStatus
    if let old {q[kSecAttrGeneric as String]=Data(old.utf8);rc=SecItemUpdate(q as CFDictionary,attr as CFDictionary)}
    else {q.merge(attr){_,y in y};rc=SecItemAdd(q as CFDictionary,nil)}
    guard rc==errSecSuccess else {throw Fail.keychain(rc)}
}

