//! Read-only Git manager bound to an explicitly trusted operator-configured local checkout.
//! No clone/fetch/push, remote calls, hooks, credentials, or commands from tool arguments.
use async_trait::async_trait;
use co_partner_contracts::v1::{ControlError, ControlResult, ErrorCode};
use sha2::Digest;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseProof {
    pub base_sha: String,
    pub target_sha: String,
}
/// Verified branch head commit SHA and single-line subject from a trusted local checkout.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct TrustedHead {
    pub sha: String,
    pub subject: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateProof {
    pub base_sha: String,
    pub candidate_sha: String,
    pub work_ref: String,
    pub dependency_shas: Vec<String>,
    pub changed_paths: Vec<String>,
    /// Changed paths whose resulting tree entries exactly equal an approved dependency.
    pub inherited_paths: Vec<String>,
}
#[async_trait]
pub trait TrustedGit: Send + Sync {
    /// Public repository identifiers only; never disclose local paths or credentials.
    fn trusted_repositories(&self) -> Vec<String> {
        Vec::new()
    }
    fn manages_project(&self, _project: &str) -> bool {
        false
    }
    fn allows_binding(&self, _project: &str, _repository: &str) -> bool {
        false
    }
    async fn head_commit(
        &self,
        _repository: &str,
        _target_ref: &str,
    ) -> ControlResult<TrustedHead> {
        Err(unverified())
    }
    async fn prepare_workspace(
        &self,
        _project: &str,
        _spec: &co_partner_contracts::v1::WorkspaceSpec,
    ) -> ControlResult<String> {
        Err(unverified())
    }
    async fn retire_workspace(
        &self,
        _project: &str,
        _repository: &str,
        _work_ref: &str,
    ) -> ControlResult<()> {
        Err(unverified())
    }
    async fn verify_base(
        &self,
        repository: &str,
        target_ref: &str,
        base: &str,
    ) -> ControlResult<BaseProof>;
    async fn verify_candidate(
        &self,
        _repository: &str,
        _target_ref: &str,
        _base: &str,
        _work_ref: &str,
        _candidate: &str,
        _dependencies: &[String],
    ) -> ControlResult<CandidateProof> {
        Err(unverified())
    }
}
#[derive(Clone)]
pub struct LocalGitManager {
    repository: String,
    checkout: PathBuf,
    slots: Arc<Semaphore>,
}
fn unverified() -> ControlError {
    ControlError{code:ErrorCode::EvidenceUnverified,message:"The trusted local Git checkout could not verify the requested repository, reference and commit.".into(),retryable:false,details:Default::default()}
}
fn git_temporarily_unavailable() -> ControlError {
    ControlError {
        code: ErrorCode::ServiceUnavailable,
        message: "Trusted Git temporarily unavailable; no workspace was force-removed.".into(),
        retryable: true,
        details: Default::default(),
    }
}
fn checkout_scan_error(e: std::io::Error) -> ControlError {
    // Another legitimate worktree can atomically rename an index/ref lock
    // while the trusted common gitdir is being inspected. Retry the whole
    // observation rather than accepting partial facts or permanently
    // misclassifying an otherwise safe workspace.
    if matches!(
        e.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::Interrupted
    ) {
        git_temporarily_unavailable()
    } else {
        unverified()
    }
}
fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
#[cfg(target_os = "linux")]
fn validate_checkout(path: &std::path::Path) -> ControlResult<()> {
    use std::{fs, os::unix::fs::MetadataExt};
    let uid = rustix::process::geteuid().as_raw();
    for ancestor in path.ancestors() {
        let m = fs::symlink_metadata(ancestor).map_err(|_| unverified())?;
        if !m.is_dir()
            || !(m.uid() == uid || m.uid() == 0)
            || m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0
        {
            return Err(unverified());
        }
    }
    let root = fs::symlink_metadata(path).map_err(|_| unverified())?;
    if root.uid() != uid || root.mode() & 0o077 != 0 {
        return Err(unverified());
    }
    let gitdir = path.join(".git");
    // Reject alternate storage/grafts and worktree indirection; manager uses a separate checkout.
    for forbidden in ["info/grafts", "objects/info/alternates", "commondir"] {
        if fs::symlink_metadata(gitdir.join(forbidden)).is_ok() {
            return Err(unverified());
        }
    }
    let mut pending = vec![gitdir];
    let mut count = 0;
    while let Some(file) = pending.pop() {
        count += 1;
        if count > 100_000 {
            return Err(unverified());
        }
        let m = fs::symlink_metadata(&file).map_err(checkout_scan_error)?;
        if !(m.uid() == uid || m.uid() == 0) || m.mode() & 0o022 != 0 {
            return Err(unverified());
        }
        if file.extension().is_some_and(|ext| ext == "promisor") {
            return Err(unverified());
        }
        if m.is_dir() {
            for entry in fs::read_dir(file).map_err(checkout_scan_error)? {
                pending.push(entry.map_err(checkout_scan_error)?.path());
                if pending.len() > 100_000 {
                    return Err(unverified());
                }
            }
        } else if !m.is_file() || m.nlink() != 1 {
            return Err(unverified());
        }
    }
    if !path.join(".git").is_dir() {
        return Err(unverified());
    }
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn validate_checkout(_: &std::path::Path) -> ControlResult<()> {
    Err(unverified())
}

impl LocalGitManager {
    pub fn new(repository: String, checkout: PathBuf) -> ControlResult<Self> {
        if repository.is_empty() || !checkout.is_absolute() {
            return Err(unverified());
        }
        let path = checkout.canonicalize().map_err(|_| unverified())?;
        if path != checkout || !path.is_dir() {
            return Err(unverified());
        }
        validate_checkout(&path)?;
        Ok(Self {
            repository,
            checkout: path,
            slots: Arc::new(Semaphore::new(4)),
        })
    }
    async fn git_raw(&self, args: &[&str], limit: u64) -> ControlResult<Vec<u8>> {
        let mut command = Command::new("/usr/bin/git");
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_NO_REPLACE_OBJECTS", "1")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "")
            .env("GIT_NO_LAZY_FETCH", "1")
            .arg("--no-replace-objects")
            .arg("-C")
            .arg(&self.checkout)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "protocol.allow=never",
            ])
            .args(args)
            .kill_on_drop(true)
            .stdin(std::process::Stdio::null());
        command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = command.spawn().map_err(|_| git_temporarily_unavailable())?;
        let mut stdout = child.stdout.take().ok_or_else(unverified)?.take(limit + 1);
        let mut stderr = child.stderr.take().ok_or_else(unverified)?.take(4097);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::try_join!(
                stdout.read_to_end(&mut out),
                stderr.read_to_end(&mut err),
                child.wait()
            )
        })
        .await
        .map_err(|_| git_temporarily_unavailable())?
        .map_err(|_| git_temporarily_unavailable())?;
        if !result.2.success() && err.len() <= 4096 {
            let msg = String::from_utf8_lossy(&err);
            if msg.contains("Unable to create")
                && msg.contains(".lock")
                && msg.contains("File exists")
            {
                return Err(git_temporarily_unavailable());
            }
        }
        if !result.2.success() || out.len() as u64 > limit || err.len() > 4096 {
            return Err(unverified());
        }
        Ok(out)
    }
    async fn git(&self, args: &[&str]) -> ControlResult<String> {
        Ok(String::from_utf8(self.git_raw(args, 8192).await?)
            .map_err(|_| unverified())?
            .trim()
            .into())
    }
    async fn check_checkout(&self, repository: &str) -> ControlResult<String> {
        if self.repository != repository {
            return Err(unverified());
        }
        let trusted = self.checkout.clone();
        tokio::task::spawn_blocking(move || validate_checkout(&trusted))
            .await
            .map_err(|_| unverified())??;
        let config = self
            .git(&["config", "--local", "--no-includes", "--list"])
            .await?;
        if config.lines().any(|line| {
            let k = line
                .split_once('=')
                .map_or(line, |(k, _)| k)
                .to_ascii_lowercase();
            k == "extensions.partialclone"
                || k == "extensions.worktreeconfig"
                || k == "core.fsmonitor"
                || k.starts_with("filter.")
                || k.starts_with("include.")
                || k.starts_with("includeif.")
                || k.starts_with("remote.") && k.ends_with(".promisor")
        }) {
            return Err(unverified());
        }
        let actual = self.git(&["rev-parse", "--show-toplevel"]).await?;
        if std::path::Path::new(&actual) != self.checkout {
            return Err(unverified());
        }
        let origin = self
            .git(&[
                "config",
                "--local",
                "--no-includes",
                "--get-all",
                "remote.origin.url",
            ])
            .await?;
        if origin != repository {
            return Err(unverified());
        }
        self.git(&["rev-parse", "--show-object-format"]).await
    }
    async fn tree_changes(
        &self,
        base: &str,
        candidate: &str,
    ) -> ControlResult<std::collections::BTreeMap<String, (String, String)>> {
        let bytes = self
            .git_raw(
                &[
                    "diff-tree",
                    "-r",
                    "--no-commit-id",
                    "--raw",
                    "--no-abbrev",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "-z",
                    base,
                    candidate,
                    "--",
                ],
                1048576,
            )
            .await?;
        if !bytes.is_empty() && bytes.last() != Some(&0) {
            return Err(unverified());
        }
        let values: Vec<_> = bytes.split(|b| *b == 0).collect();
        let mut changes = std::collections::BTreeMap::new();
        let mut i = 0;
        while i + 1 < values.len() {
            let fields = String::from_utf8(values[i].to_vec()).map_err(|_| unverified())?;
            let fields: Vec<_> = fields.split_whitespace().collect();
            if fields.len() != 5
                || !fields[0].starts_with(':')
                || fields[4].starts_with(['R', 'C'])
                || !oid(fields[3])
            {
                return Err(unverified());
            }
            let path = String::from_utf8(values[i + 1].to_vec()).map_err(|_| unverified())?;
            if path.is_empty()
                || changes
                    .insert(path, (fields[1].into(), fields[3].into()))
                    .is_some()
            {
                return Err(unverified());
            }
            i += 2;
        }
        Ok(changes)
    }
}
#[async_trait]
impl TrustedGit for LocalGitManager {
    fn trusted_repositories(&self) -> Vec<String> {
        vec![self.repository.clone()]
    }
    async fn head_commit(&self, repository: &str, target_ref: &str) -> ControlResult<TrustedHead> {
        if repository != self.repository
            || !target_ref.starts_with("refs/heads/")
            || target_ref.contains(['\n', '\r', '\0'])
        {
            return Err(unverified());
        }
        tokio::time::timeout(Duration::from_secs(10), async {
            let _slot = self.slots.acquire().await.map_err(|_| unverified())?;
            let format = self.check_checkout(repository).await?;
            let target = self
                .git(&["show-ref", "--verify", "--hash", target_ref])
                .await?;
            if !oid(&target)
                || ((format.as_str(), target.len()) != ("sha1", 40)
                    && (format.as_str(), target.len()) != ("sha256", 64))
                || self.git(&["cat-file", "-t", &target]).await? != "commit"
            {
                return Err(unverified());
            }
            let raw_subject = self.git(&["show", "-s", "--format=%s", &target]).await?;
            let subject: String = raw_subject
                .chars()
                .filter(|c| !c.is_control())
                .take(240)
                .collect();
            if self
                .git(&["show-ref", "--verify", "--hash", target_ref])
                .await?
                != target
                || self
                    .git(&[
                        "config",
                        "--local",
                        "--no-includes",
                        "--get-all",
                        "remote.origin.url",
                    ])
                    .await?
                    != repository
            {
                return Err(unverified());
            }
            Ok(TrustedHead {
                sha: target,
                subject,
            })
        })
        .await
        .map_err(|_| unverified())?
    }
    async fn verify_base(
        &self,
        repository: &str,
        target_ref: &str,
        base: &str,
    ) -> ControlResult<BaseProof> {
        if repository != self.repository
            || !target_ref.starts_with("refs/heads/")
            || target_ref.contains(['\n', '\r', '\0'])
            || !oid(base)
        {
            return Err(unverified());
        }
        tokio::time::timeout(Duration::from_secs(20), async {
            let _slot = self.slots.acquire().await.map_err(|_| unverified())?;
            let format = self.check_checkout(repository).await?;
            if (format.as_str(), base.len()) != ("sha1", 40)
                && (format.as_str(), base.len()) != ("sha256", 64)
            {
                return Err(unverified());
            }
            if self.git(&["cat-file", "-t", base]).await? != "commit" {
                return Err(unverified());
            }
            let target = self
                .git(&["show-ref", "--verify", "--hash", target_ref])
                .await?;
            if !oid(&target) || self.git(&["cat-file", "-t", &target]).await? != "commit" {
                return Err(unverified());
            }
            self.git(&["merge-base", "--is-ancestor", base, &target])
                .await?;
            // Ref or origin changed during observation: no stale proof.
            if self
                .git(&["show-ref", "--verify", "--hash", target_ref])
                .await?
                != target
                || self
                    .git(&[
                        "config",
                        "--local",
                        "--no-includes",
                        "--get-all",
                        "remote.origin.url",
                    ])
                    .await?
                    != repository
            {
                return Err(unverified());
            }
            Ok(BaseProof {
                base_sha: base.into(),
                target_sha: target,
            })
        })
        .await
        .map_err(|_| unverified())?
    }
    async fn verify_candidate(
        &self,
        repository: &str,
        target_ref: &str,
        base: &str,
        work_ref: &str,
        candidate: &str,
        dependencies: &[String],
    ) -> ControlResult<CandidateProof> {
        if !work_ref.starts_with("refs/heads/co-partner/")
            || !oid(candidate)
            || base.len() != candidate.len()
            || dependencies
                .iter()
                .any(|d| !oid(d) || d.len() != candidate.len())
        {
            return Err(unverified());
        }
        tokio::time::timeout(Duration::from_secs(20), async {
            self.verify_base(repository, target_ref, base).await?;
            let _slot = self.slots.acquire().await.map_err(|_| unverified())?;
            if self
                .git(&["show-ref", "--verify", "--hash", work_ref])
                .await?
                != candidate
                || self.git(&["cat-file", "-t", candidate]).await? != "commit"
            {
                return Err(unverified());
            }
            self.git(&["merge-base", "--is-ancestor", base, candidate])
                .await?;
            for predecessor in dependencies {
                if self.git(&["cat-file", "-t", predecessor]).await? != "commit" {
                    return Err(unverified());
                }
                self.git(&["merge-base", "--is-ancestor", predecessor, candidate])
                    .await?;
            }
            let changes = self.tree_changes(base, candidate).await?;
            let mut paths: std::collections::BTreeSet<_> = changes.keys().cloned().collect();
            let mut inherited = std::collections::BTreeSet::new();
            let mut conflicts = std::collections::BTreeSet::new();
            for predecessor in dependencies {
                for (path, result) in self.tree_changes(base, predecessor).await? {
                    paths.insert(path.clone());
                    if changes.get(&path) == Some(&result) {
                        inherited.insert(path);
                    } else {
                        conflicts.insert(path);
                    }
                }
            }
            // A restored base entry is a real change relative to a dependency.
            // Contradictory dependency entries require an explicitly authorized edit.
            inherited.retain(|p| !conflicts.contains(p));
            let paths = paths.into_iter().collect();
            if self
                .git(&["show-ref", "--verify", "--hash", work_ref])
                .await?
                != candidate
                || self
                    .git(&[
                        "config",
                        "--local",
                        "--no-includes",
                        "--get-all",
                        "remote.origin.url",
                    ])
                    .await?
                    != repository
            {
                return Err(unverified());
            }
            Ok(CandidateProof {
                base_sha: base.into(),
                candidate_sha: candidate.into(),
                work_ref: work_ref.into(),
                dependency_shas: dependencies.to_vec(),
                changed_paths: paths,
                inherited_paths: inherited.into_iter().collect(),
            })
        })
        .await
        .map_err(|_| unverified())?
    }
}

// Local trusted Git authority: no external operation is executed, only immutable objects
// and exact refs in the separately operator-controlled checkout are observed.
#[async_trait]
impl crate::github_manager::TrustedDelivery for LocalGitManager {
    fn supports_mode(&self, mode: co_partner_contracts::v1::DeliveryMode) -> bool {
        mode == co_partner_contracts::v1::DeliveryMode::VerifiedMerge
    }
    async fn verify_target(
        &self,
        repository: &str,
        target_ref: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<()> {
        if expected == candidate
            || !oid(candidate)
            || self
                .verify_base(repository, target_ref, expected)
                .await?
                .target_sha
                != expected
        {
            return Err(unverified());
        }
        self.git(&["merge-base", "--is-ancestor", expected, candidate])
            .await?;
        if self
            .verify_base(repository, target_ref, expected)
            .await?
            .target_sha
            != expected
        {
            return Err(unverified());
        }
        Ok(())
    }
    async fn capture_no_effect_token(
        &self,
        repository: &str,
        target_ref: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<Option<String>> {
        use std::io::Read;
        if self
            .verify_target(repository, target_ref, expected, candidate)
            .await
            .is_err()
        {
            return Err(unverified());
        }
        self.git(&["check-ref-format", target_ref]).await?;
        if self
            .git(&[
                "config",
                "--local",
                "--no-includes",
                "--bool",
                "--get",
                "core.logAllRefUpdates",
            ])
            .await?
            .as_str()
            != "true"
        {
            return Ok(None);
        }
        if self.git(&["reflog", "exists", target_ref]).await.is_err() {
            return Ok(None);
        }
        let path = self.checkout.join(".git/logs").join(target_ref);
        let token = tokio::task::spawn_blocking(move || {
            let file = std::fs::File::open(path).map_err(|_| unverified())?;
            let mut bytes = Vec::new();
            file.take(1_048_577)
                .read_to_end(&mut bytes)
                .map_err(|_| unverified())?;
            if bytes.is_empty() || bytes.len() > 1_048_576 {
                return Err(unverified());
            }
            Ok(format!(
                "local-reflog-sha256:{}",
                hex::encode(sha2::Sha256::digest(bytes))
            ))
        })
        .await
        .map_err(|_| unverified())??;
        if self
            .verify_base(repository, target_ref, expected)
            .await?
            .target_sha
            != expected
        {
            return Err(unverified());
        }
        Ok(Some(token))
    }
    async fn verify_no_effect(
        &self,
        repository: &str,
        target_ref: &str,
        expected: &str,
        candidate: &str,
        token: &str,
    ) -> ControlResult<()> {
        let first = self
            .capture_no_effect_token(repository, target_ref, expected, candidate)
            .await?;
        let second = self
            .capture_no_effect_token(repository, target_ref, expected, candidate)
            .await?;
        if first.as_deref() != Some(token) || second.as_deref() != Some(token) {
            return Err(unverified());
        }
        Ok(())
    }
    async fn observe_merge(
        &self,
        repository: &str,
        target_ref: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<crate::github_manager::ExternalDeliveryProof> {
        if expected == candidate || !oid(candidate) {
            return Err(unverified());
        }
        tokio::time::timeout(Duration::from_secs(20), async {
            let before = self.verify_base(repository, target_ref, expected).await?;
            self.git(&["merge-base", "--is-ancestor", expected, candidate])
                .await?;
            if self.git(&["cat-file", "-t", candidate]).await? != "commit" {
                return Err(unverified());
            }
            if before.target_sha != candidate {
                let parents = self
                    .git(&["show", "-s", "--format=%P", &before.target_sha])
                    .await?;
                let a = self.git(&["show", "-s", "--format=%T", candidate]).await?;
                let b = self
                    .git(&["show", "-s", "--format=%T", &before.target_sha])
                    .await?;
                if parents != format!("{expected} {candidate}") || !oid(&a) || a != b {
                    return Err(unverified());
                }
            }
            if self.verify_base(repository, target_ref, expected).await? != before {
                return Err(unverified());
            }
            Ok(crate::github_manager::ExternalDeliveryProof {
                repository_url: repository.into(),
                target_ref: target_ref.into(),
                expected_target_sha: expected.into(),
                candidate_sha: candidate.into(),
                observed_sha: before.target_sha.clone(),
                provider_ref: format!(
                    "local-git-merge:{}:{}",
                    hex::encode(sha2::Sha256::digest(repository.as_bytes())),
                    before.target_sha
                ),
                artifact_digests: vec![],
            })
        })
        .await
        .map_err(|_| unverified())?
    }
    async fn observe_release(
        &self,
        _repository: &str,
        _target_ref: &str,
        _expected: &str,
        _candidate: &str,
        _release_expected: &crate::github_manager::ReleaseExpectation,
    ) -> ControlResult<crate::github_manager::ExternalDeliveryProof> {
        Err(unverified())
    }
}

#[cfg(target_os = "linux")]
mod registry;
#[cfg(target_os = "linux")]
pub use registry::LocalGitRegistry;
