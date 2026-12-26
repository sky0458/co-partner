// This file is NOT compiled by build.py. Only the disposable macOS wire-test binary
// has this private test CA, fixed at build time. The release client uses system trust.
import Foundation
import Security

extension NoRedirect {
    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition,URLCredential?)->Void) {
        let space=challenge.protectionSpace
        guard space.authenticationMethod==NSURLAuthenticationMethodServerTrust,
              space.host=="127.0.0.1", space.host==profileOrigin.host, space.port==profileOrigin.port,
              let trust=space.serverTrust, let raw=Data(base64Encoded:fixtureCA),
              let cert=SecCertificateCreateWithData(nil,raw as CFData),
              SecTrustSetPolicies(trust,SecPolicyCreateSSL(true,space.host as CFString))==errSecSuccess,
              SecTrustSetAnchorCertificates(trust,[cert] as CFArray)==errSecSuccess,
              SecTrustSetAnchorCertificatesOnly(trust,true)==errSecSuccess,
              SecTrustEvaluateWithError(trust,nil)
        else { completionHandler(.cancelAuthenticationChallenge,nil);return }
        completionHandler(.useCredential,URLCredential(trust:trust))
    }
}
