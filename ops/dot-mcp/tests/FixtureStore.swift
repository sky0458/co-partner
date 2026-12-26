import Foundation
// Test-only storage model in a unique 0700 temporary directory; NEVER linked into the release.
func boxURL() -> URL {URL(fileURLWithPath:fixtureBox)}
func registeredClient() throws -> String? {
 guard FileManager.default.fileExists(atPath:fixtureBox) else {return nil}
 return try loadCredential().0
}
func loadCredential() throws -> (String,Data) {
 let obj=try json(Data(contentsOf:boxURL()))
 guard let id=obj["id"] as? String,exactClient(id),let x=obj["secret"] as? String,validSecret(Data(x.utf8)) else {throw Fail.invalid}
 return(id,Data(x.utf8))
}
func persistCredential(_ id:String,_ key:Data,replacing old:String?) throws {
 guard try registeredClient()==old else {throw Fail.denied}
 try JSONSerialization.data(withJSONObject:["id":id,"secret":String(decoding:key,as:UTF8.self)]).write(to:boxURL(),options:.atomic)
}

