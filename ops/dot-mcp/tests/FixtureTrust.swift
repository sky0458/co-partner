// This file is NOT compiled by build.py. Only the disposable macOS wire-test binary
// has this private test CA, fixed at build time. The release client uses system trust.
import Foundation
import Security

extension NoRedirect {
    @objc func urlSession(_ session: URLSession, task: URLSessionTask, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition,URLCredential?)->Void) {
        decideFixture(challenge,completionHandler)
    }
    @objc func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
                    completionHandler: @escaping @Sendable (URLSession.AuthChallengeDisposition,URLCredential?)->Void) {
        decideFixture(challenge,completionHandler)
    }
    private func decideFixture(_ challenge:URLAuthenticationChallenge,_ completionHandler:@Sendable (URLSession.AuthChallengeDisposition,URLCredential?)->Void) {
        let space=challenge.protectionSpace
        fputs("fixture trust delegate called.\n",stderr)
        var trustError:CFError?
        guard space.authenticationMethod==NSURLAuthenticationMethodServerTrust,
              space.host=="127.0.0.1", space.host==profileOrigin.host, space.port==profileOrigin.port,
              let trust=space.serverTrust, let raw=Data(base64Encoded:fixtureCA),
              let cert=SecCertificateCreateWithData(nil,raw as CFData),
              SecTrustSetPolicies(trust,SecPolicyCreateSSL(true,space.host as CFString))==errSecSuccess,
              SecTrustSetAnchorCertificates(trust,[cert] as CFArray)==errSecSuccess,
              SecTrustSetAnchorCertificatesOnly(trust,true)==errSecSuccess,
              SecTrustEvaluateWithError(trust,&trustError)
        else { let code=trustError.map{CFErrorGetCode($0)} ?? 0; fputs("fixture TLS challenge declined (code \(code)).\n",stderr);completionHandler(.cancelAuthenticationChallenge,nil);return }
        fputs("fixture chain validated by SecTrust.\n",stderr)
        completionHandler(.useCredential,URLCredential(trust:trust))
    }
}

