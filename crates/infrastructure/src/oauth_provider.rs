//! RFC 7662 introspection against one explicit private authorization server.
//! No token issuer, password grant, signing key, forwarded identity or discovery from untrusted data.
use chrono::Utc;
use co_partner_contracts::v1::{FederatedProfile, FederatedSubject};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    issuer: String,
    resource: String,
    introspection_endpoint: String,
    introspection_client_id: String,
    introspection_secret_file: PathBuf,
    ca_pem_file: Option<PathBuf>,
    workbench_client_id: String,
    clients: BTreeMap<String, Binding>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    kind: String,
    subjects: BTreeSet<String>,
    #[serde(default)]
    admin_subjects: BTreeSet<String>,
}
#[derive(Deserialize)]
struct Reply {
    active: bool,
    iss: Option<String>,
    aud: Option<serde_json::Value>,
    client_id: Option<String>,
    sub: Option<String>,
    scope: Option<String>,
    exp: Option<i64>,
    iat: Option<i64>,
    nbf: Option<i64>,
    token_type: Option<String>,
}
/// Intentionally redacted: no inspected tokens, upstream payloads or credential locations escape.
#[derive(Debug)]
pub struct FederationRejected;
impl std::fmt::Display for FederationRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Trusted OAuth federation request or profile rejected")
    }
}
impl std::error::Error for FederationRejected {}
pub struct OAuthProvider {
    profile: FederatedProfile,
    client: reqwest::Client,
    endpoint: Url,
    rs_client: String,
    secret: String,
    bindings: BTreeMap<String, Binding>,
}
pub(crate) fn read_private(path: &Path, secret: bool) -> Result<Vec<u8>, FederationRejected> {
    use std::os::unix::fs::MetadataExt;
    let uid = rustix::process::geteuid().as_raw();
    if !path.is_absolute() || path.canonicalize().map_err(|_| FederationRejected)? != path {
        return Err(FederationRejected);
    }
    for (i, a) in path.ancestors().enumerate() {
        let m = std::fs::symlink_metadata(a).map_err(|_| FederationRejected)?;
        if !(m.uid() == uid || m.uid() == 0)
            || (i == 0
                && (!m.is_file()
                    || m.nlink() != 1
                    || m.mode() & if secret { 0o077 } else { 0o022 } != 0))
            || (i > 0 && (!m.is_dir() || m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0))
        {
            return Err(FederationRejected);
        }
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| FederationRejected)?
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| FederationRejected)?;
    if bytes.is_empty() || bytes.len() > 65536 {
        Err(FederationRejected)
    } else {
        Ok(bytes)
    }
}
fn https(value: &str) -> Result<Url, FederationRejected> {
    let u = Url::parse(value).map_err(|_| FederationRejected)?;
    if u.scheme() != "https"
        || u.host_str().is_none()
        || !u.username().is_empty()
        || u.password().is_some()
        || u.fragment().is_some()
        || u.query().is_some()
    {
        return Err(FederationRejected);
    }
    Ok(u)
}
fn bounded(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control) && s.trim() == s
}
impl OAuthProvider {
    pub fn load(path: &Path) -> Result<Self, FederationRejected> {
        let s: Settings =
            serde_json::from_slice(&read_private(path, false)?).map_err(|_| FederationRejected)?;
        let issuer = https(&s.issuer)?;
        let endpoint = https(&s.introspection_endpoint)?;
        let res = https(&s.resource)?;
        if issuer.origin() != endpoint.origin()
            || res.path() != "/mcp"
            || !bounded(&s.introspection_client_id, 256)
            || s.clients.len() > 128
            || !s
                .clients
                .get(&s.workbench_client_id)
                .is_some_and(|b| b.kind == "HUMAN")
        {
            return Err(FederationRejected);
        }
        let mut enrolled = BTreeSet::new();
        for (id, b) in &s.clients {
            if !bounded(id, 256)
                || !matches!(b.kind.as_str(), "HUMAN" | "EXECUTOR")
                || (!b.admin_subjects.is_empty()
                    && (b.kind != "HUMAN" || !b.admin_subjects.is_subset(&b.subjects)))
                || b.subjects.is_empty()
                || b.subjects.len() > 1000
                || b.subjects
                    .iter()
                    .any(|v| !bounded(v, 1024) || !enrolled.insert(v.clone()))
            {
                return Err(FederationRejected);
            }
        }
        let secret = String::from_utf8(read_private(&s.introspection_secret_file, true)?)
            .map_err(|_| FederationRejected)?;
        let secret = secret.trim_end_matches(['\r', '\n']).to_owned();
        if !bounded(&secret, 4096) {
            return Err(FederationRejected);
        }
        let mut builder = reqwest::Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(4))
            .connect_timeout(Duration::from_secs(2));
        if let Some(p) = s.ca_pem_file {
            builder = builder.add_root_certificate(
                reqwest::Certificate::from_pem(&read_private(&p, false)?)
                    .map_err(|_| FederationRejected)?,
            );
        }
        let profile = FederatedProfile {
            issuer: s.issuer,
            resource: s.resource,
            origin: res.origin().ascii_serialization(),
            workbench_client_id: s.workbench_client_id,
        };
        Ok(Self {
            profile,
            client: builder.build().map_err(|_| FederationRejected)?,
            endpoint,
            rs_client: s.introspection_client_id,
            secret,
            bindings: s.clients,
        })
    }
    pub fn profile(&self) -> &FederatedProfile {
        &self.profile
    }
    pub async fn validate(&self, bearer: &str) -> Result<FederatedSubject, FederationRejected> {
        if !bounded(bearer, 8192) || bearer.bytes().any(|c| c.is_ascii_whitespace()) {
            return Err(FederationRejected);
        }
        let mut r = self
            .client
            .post(self.endpoint.clone())
            .form(&[
                ("client_id", self.rs_client.as_str()),
                ("client_secret", self.secret.as_str()),
                ("token", bearer),
                ("token_type_hint", "access_token"),
            ])
            .send()
            .await
            .map_err(|_| FederationRejected)?;
        if !r.status().is_success() || r.content_length().is_some_and(|n| n > 32768) {
            return Err(FederationRejected);
        }
        let mut buf = Vec::new();
        while let Some(b) = r.chunk().await.map_err(|_| FederationRejected)? {
            if buf.len() + b.len() > 32768 {
                return Err(FederationRejected);
            }
            buf.extend_from_slice(&b);
        }
        let body: Reply = serde_json::from_slice(&buf).map_err(|_| FederationRejected)?;
        let now = Utc::now().timestamp();
        let (exp, iat, sub, cid) = (
            body.exp.ok_or(FederationRejected)?,
            body.iat.ok_or(FederationRejected)?,
            body.sub.ok_or(FederationRejected)?,
            body.client_id.ok_or(FederationRejected)?,
        );
        let b = self.bindings.get(&cid).ok_or(FederationRejected)?;
        let a = body.aud.ok_or(FederationRejected)?;
        let audience = a.as_str() == Some(&self.profile.resource)
            || a.as_array()
                .is_some_and(|x| x.len() == 1 && x[0].as_str() == Some(&self.profile.resource));
        if !body.active
            || !audience
            || body.iss.as_deref() != Some(&self.profile.issuer)
            || !b.subjects.contains(&sub)
            || !body
                .token_type
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case("Bearer"))
            || iat > now
            || exp <= now
            || exp <= iat
            || exp.saturating_sub(iat) > 3600
            || body.nbf.is_some_and(|n| n > now)
            || !body.scope.as_deref().is_some_and(|x| {
                x.len() <= 4096 && x.split_ascii_whitespace().any(|s| s == "co-partner:mcp")
            })
        {
            return Err(FederationRejected);
        }
        Ok(FederatedSubject {
            independently_enrolled_admin: b.kind == "HUMAN"
                && b.admin_subjects.contains(&sub)
                && body
                    .scope
                    .as_deref()
                    .is_some_and(|s| s.split_ascii_whitespace().any(|v| v == "co-partner:admin")),
            issuer: self.profile.issuer.clone(),
            subject: sub,
            kind: b.kind.clone(),
            expires_at: exp,
        })
    }
}
