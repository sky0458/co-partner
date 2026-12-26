// Test-only classification. Reports booleans, not actual local paths or user data.
import Foundation
import Darwin
@main struct PathProbe {
    static func main() {
        let path=CommandLine.arguments[1]
        let url=URL(fileURLWithPath:path),parent=url.deletingLastPathComponent()
        var meta=stat(); let statOK=stat(parent.path,&meta)==0
        print("fixture result preflight: standardized_identical=\(url.standardizedFileURL.path==path), parent_resolves_identically=\(parent.resolvingSymlinksInPath().path==parent.path), parent_owned=\(statOK && meta.st_uid==geteuid()), owner_only=\(statOK && meta.st_mode & 0o077 == 0)")
        do {let result=try PrivateResult(path:path);try result.store(["test":true]);print("fixture private result reserved and synced")}
        catch {print("fixture result refused by path preflight");exit(1)}
    }
}
