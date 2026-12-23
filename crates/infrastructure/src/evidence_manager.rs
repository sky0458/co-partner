//! Trusted local provider records; external executors cannot write the operator-controlled root.
//! No user-provided URI is opened and no network requests are issued.
use async_trait::async_trait;
use co_partner_contracts::v1::{ControlError, ControlResult, ErrorCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EvidenceExpectation {
    pub repository_url: String,
    pub project_id: String,
    pub work_item_id: String,
    pub candidate_sha: String,
    pub candidate_epoch: i64,
    pub kind: String,
    pub source: String,
    pub check_key: String,
    pub conclusion: String,
    pub sha256: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Ord, PartialOrd)]
pub struct EvidenceScope {
    pub repository_url: String,
    pub project_id: String,
    pub work_item_id: String,
    pub candidate_sha: String,
    pub candidate_epoch: i64,
    pub kind: String,
    pub source: String,
    pub check_key: String,
}
impl From<&EvidenceExpectation> for EvidenceScope {
    fn from(e: &EvidenceExpectation) -> Self {
        Self {
            repository_url: e.repository_url.clone(),
            project_id: e.project_id.clone(),
            work_item_id: e.work_item_id.clone(),
            candidate_sha: e.candidate_sha.clone(),
            candidate_epoch: e.candidate_epoch,
            kind: e.kind.clone(),
            source: e.source.clone(),
            check_key: e.check_key.clone(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct TrustedRecord {
    repository_url: String,
    project_id: String,
    work_item_id: String,
    candidate_sha: String,
    candidate_epoch: i64,
    kind: String,
    source: String,
    check_key: String,
    conclusion: String,
    sha256: Option<String>,
    provider_revision: i64,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvidenceProof {
    pub expectation: EvidenceExpectation,
    pub provider_subject: String,
    pub provider_revision: i64,
    pub source_check_ref: String,
}
/// Authoritative immutable candidate metadata from the repository, never from the MCP caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateFreshness {
    pub created_at_ms: i64,
    pub work_ref: String,
}
#[async_trait]
pub trait TrustedEvidence: Send + Sync {
    async fn verify(
        &self,
        reference: &str,
        expected: &EvidenceExpectation,
    ) -> ControlResult<EvidenceProof>;
    async fn verify_fresh(
        &self,
        reference: &str,
        expected: &EvidenceExpectation,
        _fresh: &CandidateFreshness,
    ) -> ControlResult<EvidenceProof> {
        self.verify(reference, expected).await
    }
    async fn latest_fresh(
        &self,
        scopes: &[EvidenceScope],
        _fresh: &CandidateFreshness,
    ) -> ControlResult<Vec<EvidenceProof>> {
        self.latest(scopes).await
    }
    /// Query current authoritative results by scope, not by any caller-selected record.
    async fn latest(&self, _scopes: &[EvidenceScope]) -> ControlResult<Vec<EvidenceProof>> {
        Err(unverified())
    }
}
#[derive(Clone)]
pub struct LocalEvidenceManager {
    root: PathBuf,
}
fn unverified() -> ControlError {
    ControlError {
        code: ErrorCode::EvidenceUnverified,
        message: "Trusted local evidence record did not verify the exact requested result.".into(),
        retryable: false,
        details: Default::default(),
    }
}
fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
#[cfg(target_os = "linux")]
fn trusted_root(root: &Path) -> ControlResult<()> {
    use std::{fs, os::unix::fs::MetadataExt};
    let uid = rustix::process::geteuid().as_raw();
    if !root.is_absolute() || root.canonicalize().map_err(|_| unverified())? != root {
        return Err(unverified());
    }
    for parent in root.ancestors() {
        let m = fs::symlink_metadata(parent).map_err(|_| unverified())?;
        if !m.is_dir()
            || !(m.uid() == uid || m.uid() == 0)
            || m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0
        {
            return Err(unverified());
        }
    }
    let m = fs::metadata(root).map_err(|_| unverified())?;
    if m.uid() != uid || m.mode() & 0o077 != 0 {
        return Err(unverified());
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn trusted_root(_: &Path) -> ControlResult<()> {
    Err(unverified())
}
#[cfg(target_os = "linux")]
fn read_record(root: &Path, reference: &str) -> ControlResult<Vec<u8>> {
    use std::{fs, os::unix::fs::MetadataExt};
    trusted_root(root)?;
    if reference.is_empty()
        || reference.len() > 128
        || !reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(unverified());
    }
    let path = root.join(format!("{reference}.json"));
    let m = fs::symlink_metadata(&path).map_err(|_| unverified())?;
    if !m.is_file()
        || m.uid() != rustix::process::geteuid().as_raw()
        || m.mode() & 0o077 != 0
        || m.nlink() != 1
        || m.len() > 16384
    {
        return Err(unverified());
    }
    let mut bytes = Vec::new();
    let file = fs::File::open(&path).map_err(|_| unverified())?;
    let opened = file.metadata().map_err(|_| unverified())?;
    if opened.ino() != m.ino() || opened.dev() != m.dev() {
        return Err(unverified());
    }
    file.take(16385)
        .read_to_end(&mut bytes)
        .map_err(|_| unverified())?;
    if bytes.len() > 16384 {
        return Err(unverified());
    }
    Ok(bytes)
}
#[cfg(not(target_os = "linux"))]
fn read_record(_: &Path, _: &str) -> ControlResult<Vec<u8>> {
    Err(unverified())
}
fn parse_record(bytes: &[u8]) -> ControlResult<EvidenceProof> {
    let record: TrustedRecord = serde_json::from_slice(bytes).map_err(|_| unverified())?;
    let actual = EvidenceExpectation {
        repository_url: record.repository_url,
        project_id: record.project_id,
        work_item_id: record.work_item_id,
        candidate_sha: record.candidate_sha,
        candidate_epoch: record.candidate_epoch,
        kind: record.kind,
        source: record.source,
        check_key: record.check_key,
        conclusion: record.conclusion,
        sha256: record.sha256,
    };
    if record.provider_revision <= 0
        || !matches!(
            actual.conclusion.as_str(),
            "PASS" | "FAIL" | "UNKNOWN" | "INFO"
        )
    {
        return Err(unverified());
    }
    let provider_subject = format!(
        "local:{}:{}:{}",
        hash(actual.repository_url.as_bytes()),
        hash(actual.source.as_bytes()),
        hash(actual.check_key.as_bytes())
    );
    Ok(EvidenceProof {
        expectation: actual,
        provider_subject,
        provider_revision: record.provider_revision,
        source_check_ref: format!("local-record-sha256:{}", hash(bytes)),
    })
}
fn latest_records(root: &Path, scopes: &[EvidenceScope]) -> ControlResult<Vec<EvidenceProof>> {
    use std::collections::{BTreeMap, BTreeSet};
    trusted_root(root)?;
    if scopes.len() > 1000 {
        return Err(unverified());
    }
    let wanted: BTreeSet<_> = scopes.iter().cloned().collect();
    let mut latest: BTreeMap<EvidenceScope, EvidenceProof> = BTreeMap::new();
    for (index, entry) in std::fs::read_dir(root)
        .map_err(|_| unverified())?
        .enumerate()
    {
        if index >= 10000 {
            return Err(unverified());
        }
        let path = entry.map_err(|_| unverified())?.path();
        if path.extension().is_none_or(|v| v != "json") {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|v| v.to_str())
            .ok_or_else(unverified)?;
        let proof = parse_record(&read_record(root, name)?)?;
        let scope = EvidenceScope::from(&proof.expectation);
        if !wanted.contains(&scope) {
            continue;
        }
        match latest.get(&scope) {
            None => {
                latest.insert(scope, proof);
            }
            Some(previous) if proof.provider_revision > previous.provider_revision => {
                latest.insert(scope, proof);
            }
            Some(previous)
                if proof.provider_revision == previous.provider_revision
                    && previous.expectation.conclusion != "CONFLICT"
                    && proof.expectation != previous.expectation =>
            {
                let mut conflict = previous.clone();
                conflict.expectation.conclusion = "CONFLICT".into();
                conflict.expectation.sha256 = None;
                conflict.source_check_ref = "trusted-source-conflict".into();
                latest.insert(scope, conflict);
            }
            _ => {}
        }
    }
    Ok(latest.into_values().collect())
}
impl LocalEvidenceManager {
    pub fn new(root: PathBuf) -> ControlResult<Self> {
        trusted_root(&root)?;
        Ok(Self { root })
    }
}
#[async_trait]
impl TrustedEvidence for LocalEvidenceManager {
    async fn verify(
        &self,
        reference: &str,
        expected: &EvidenceExpectation,
    ) -> ControlResult<EvidenceProof> {
        let root = self.root.clone();
        let reference = reference.to_owned();
        let bytes = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || read_record(&root, &reference)),
        )
        .await
        .map_err(|_| unverified())?
        .map_err(|_| unverified())??;
        let proof = parse_record(&bytes)?;
        if proof.expectation != *expected {
            return Err(unverified());
        }
        Ok(proof)
    }
    async fn latest(&self, scopes: &[EvidenceScope]) -> ControlResult<Vec<EvidenceProof>> {
        let root = self.root.clone();
        let scopes = scopes.to_vec();
        tokio::time::timeout(
            Duration::from_secs(5),
            tokio::task::spawn_blocking(move || latest_records(&root, &scopes)),
        )
        .await
        .map_err(|_| unverified())?
        .map_err(|_| unverified())?
    }
}
