use super::*;
/// Immutable external delivery observation, never an instruction to merge or publish.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalDeliveryProof {
    pub repository_url: String,
    pub target_ref: String,
    pub expected_target_sha: String,
    pub candidate_sha: String,
    pub observed_sha: String,
    pub provider_ref: String,
    pub artifact_digests: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseExpectation {
    pub release_id: String,
    pub authorized_at_ms: i64,
    pub artifact_sha256: Vec<String>,
}
#[async_trait]
pub trait TrustedDelivery: Send + Sync {
    fn supports_mode(&self, mode: crate::contracts::v1::DeliveryMode) -> bool;
    async fn verify_target(
        &self,
        repository: &str,
        target_ref: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<()>;
    /// Read-only baseline for an authority capable of proving no target effect.
    async fn capture_no_effect_token(
        &self,
        _repository: &str,
        _target_ref: &str,
        _expected: &str,
        _candidate: &str,
    ) -> ControlResult<Option<String>> {
        Ok(None)
    }
    async fn verify_no_effect(
        &self,
        _repository: &str,
        _target_ref: &str,
        _expected: &str,
        _candidate: &str,
        _token: &str,
    ) -> ControlResult<()> {
        Err(unavailable())
    }
    async fn observe_merge(
        &self,
        repository: &str,
        target_ref: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<ExternalDeliveryProof>;
    async fn observe_release(
        &self,
        repository: &str,
        target_ref: &str,
        expected: &str,
        candidate: &str,
        release_expected: &ReleaseExpectation,
    ) -> ControlResult<ExternalDeliveryProof>;
}

#[derive(Clone)]
pub struct GitHubDeliveryManager {
    api: Arc<dyn GitHubJson>,
    repositories: BTreeMap<String, i64>,
    slots: Arc<tokio::sync::Semaphore>,
}
#[derive(Deserialize)]
struct GitObject {
    sha: String,
    #[serde(rename = "type")]
    kind: String,
}
#[derive(Deserialize)]
struct GitRef {
    #[serde(rename = "ref")]
    name: String,
    object: GitObject,
}
#[derive(Deserialize)]
struct CommitObject {
    sha: String,
    tree: ObjectOid,
    parents: Vec<ObjectOid>,
}
#[derive(Deserialize)]
struct ObjectOid {
    sha: String,
}
impl GitHubDeliveryManager {
    pub fn new(
        bindings: &[GitHubWorkflowBinding],
        read_token: Option<&str>,
    ) -> ControlResult<Self> {
        Self::with_api(bindings, Arc::new(OfficialGitHub::new(read_token)?))
    }
    pub(super) fn with_api(
        bindings: &[GitHubWorkflowBinding],
        api: Arc<dyn GitHubJson>,
    ) -> ControlResult<Self> {
        let mut repositories = BTreeMap::new();
        for b in bindings {
            RepoName::parse(&b.repository_url)?;
            if b.repository_id <= 0
                || repositories
                    .insert(b.repository_url.clone(), b.repository_id)
                    .is_some_and(|old| old != b.repository_id)
            {
                return Err(unavailable());
            }
        }
        if repositories.is_empty() {
            return Err(unavailable());
        }
        Ok(Self {
            api,
            repositories,
            slots: Arc::new(tokio::sync::Semaphore::new(4)),
        })
    }
    async fn identity(&self, url: &str) -> ControlResult<RepoName> {
        let id = *self.repositories.get(url).ok_or_else(unavailable)?;
        let repo = RepoName::parse(url)?;
        let actual: RepositoryIdentity = serde_json::from_value(
            self.api
                .get(&["repos", &repo.owner, &repo.name], &[])
                .await?,
        )
        .map_err(|_| unavailable())?;
        if actual.id != id || !actual.full_name.eq_ignore_ascii_case(&repo.full()) {
            return Err(unavailable());
        }
        Ok(repo)
    }
    async fn reference(&self, repo: &RepoName, name: &str) -> ControlResult<String> {
        if name.len() > 1024 || !name.starts_with("refs/") || name.contains(['\r', '\n', '\0']) {
            return Err(unavailable());
        }
        let mut path = vec!["repos", &repo.owner, &repo.name, "git", "ref"];
        path.extend(name[5..].split('/'));
        let actual: GitRef =
            serde_json::from_value(self.api.get(&path, &[]).await?).map_err(|_| unavailable())?;
        if actual.name != name || actual.object.kind != "commit" || !oid(&actual.object.sha) {
            return Err(unavailable());
        }
        Ok(actual.object.sha)
    }
    async fn commit(&self, repo: &RepoName, sha: &str) -> ControlResult<CommitObject> {
        if !oid(sha) {
            return Err(unavailable());
        }
        let actual: CommitObject = serde_json::from_value(
            self.api
                .get(
                    &["repos", &repo.owner, &repo.name, "git", "commits", sha],
                    &[],
                )
                .await?,
        )
        .map_err(|_| unavailable())?;
        if actual.sha != sha
            || !oid(&actual.tree.sha)
            || actual.parents.iter().any(|p| !oid(&p.sha))
        {
            return Err(unavailable());
        }
        Ok(actual)
    }
    async fn merge(
        &self,
        url: &str,
        target: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<ExternalDeliveryProof> {
        if !target.starts_with("refs/heads/")
            || !oid(expected)
            || !oid(candidate)
            || expected == candidate
        {
            return Err(unavailable());
        }
        let repo = self.identity(url).await?;
        let observed = self.reference(&repo, target).await?;
        let c = self.commit(&repo, candidate).await?;
        if observed != candidate {
            let m = self.commit(&repo, &observed).await?;
            if m.parents.len() != 2
                || m.parents[0].sha != expected
                || m.parents[1].sha != candidate
                || m.tree.sha != c.tree.sha
            {
                return Err(unavailable());
            }
        }
        // Exact base ancestry, never infer equivalence from a squash/rebase.
        let compare = format!("{expected}...{candidate}");
        let ancestry = self
            .api
            .get(
                &["repos", &repo.owner, &repo.name, "compare", &compare],
                &[("per_page", "1".into())],
            )
            .await?;
        if ancestry["merge_base_commit"]["sha"].as_str() != Some(expected)
            || ancestry["status"].as_str() != Some("ahead")
        {
            return Err(unavailable());
        }
        if self.reference(&repo, target).await? != observed {
            return Err(unavailable());
        }
        Ok(ExternalDeliveryProof {
            repository_url: url.into(),
            target_ref: target.into(),
            expected_target_sha: expected.into(),
            candidate_sha: candidate.into(),
            provider_ref: format!("github-merge:{}:{observed}", self.repositories[url]),
            observed_sha: observed,
            artifact_digests: vec![],
        })
    }
}
#[async_trait]
impl TrustedDelivery for GitHubDeliveryManager {
    fn supports_mode(&self, mode: crate::contracts::v1::DeliveryMode) -> bool {
        matches!(
            mode,
            crate::contracts::v1::DeliveryMode::VerifiedMerge
                | crate::contracts::v1::DeliveryMode::VerifiedRelease
        )
    }
    async fn verify_target(
        &self,
        url: &str,
        target: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<()> {
        tokio::time::timeout(Duration::from_secs(30), async {
            let _slot = self.slots.acquire().await.map_err(|_| temporary())?;
            if !target.starts_with("refs/heads/")
                || !oid(expected)
                || !oid(candidate)
                || expected == candidate
            {
                return Err(unavailable());
            }
            let repo = self.identity(url).await?;
            if self.reference(&repo, target).await? != expected {
                return Err(unavailable());
            }
            let compare = format!("{expected}...{candidate}");
            let ancestry = self
                .api
                .get(
                    &["repos", &repo.owner, &repo.name, "compare", &compare],
                    &[("per_page", "1".into())],
                )
                .await?;
            if ancestry["merge_base_commit"]["sha"].as_str() != Some(expected)
                || ancestry["status"].as_str() != Some("ahead")
            {
                return Err(unavailable());
            }
            if self.reference(&repo, target).await? != expected {
                return Err(unavailable());
            }
            Ok(())
        })
        .await
        .map_err(|_| temporary())?
    }
    async fn observe_merge(
        &self,
        url: &str,
        target: &str,
        expected: &str,
        candidate: &str,
    ) -> ControlResult<ExternalDeliveryProof> {
        tokio::time::timeout(Duration::from_secs(30), async {
            let _slot = self.slots.acquire().await.map_err(|_| temporary())?;
            self.merge(url, target, expected, candidate).await
        })
        .await
        .map_err(|_| temporary())?
    }
    async fn observe_release(
        &self,
        url: &str,
        target: &str,
        expected: &str,
        candidate: &str,
        release_expected: &ReleaseExpectation,
    ) -> ControlResult<ExternalDeliveryProof> {
        tokio::time::timeout(Duration::from_secs(30), async {
            let _slot = self.slots.acquire().await.map_err(|_| temporary())?;
            let release_id = release_expected.release_id.as_str();
            let n = release_id.parse::<i64>().map_err(|_| unavailable())?;
            if n <= 0 || n.to_string() != release_id {
                return Err(unavailable());
            }
            let mut proof = self.merge(url, target, expected, candidate).await?;
            let repo = self.identity(url).await?;
            let read_release = || async {
                self.api
                    .get(
                        &["repos", &repo.owner, &repo.name, "releases", release_id],
                        &[],
                    )
                    .await
            };
            let read_assets = || async {
                self.api
                    .get(
                        &[
                            "repos",
                            &repo.owner,
                            &repo.name,
                            "releases",
                            release_id,
                            "assets",
                        ],
                        &[("per_page", "100".into())],
                    )
                    .await
            };
            let release = read_release().await?;
            let assets = read_assets().await?;
            let snapshot = release_snapshot(&release, &assets, release_expected)?;
            let tag = snapshot.0.as_str();
            if self.reference(&repo, &format!("refs/tags/{tag}")).await? != candidate {
                return Err(unavailable());
            }
            let second = release_snapshot(
                &read_release().await?,
                &read_assets().await?,
                release_expected,
            )?;
            if snapshot != second
                || self.reference(&repo, target).await? != proof.observed_sha
                || self.reference(&repo, &format!("refs/tags/{tag}")).await? != candidate
            {
                return Err(unavailable());
            }
            proof.provider_ref = format!("github-release:{n}");
            proof.artifact_digests = snapshot.2;
            Ok(proof)
        })
        .await
        .map_err(|_| temporary())?
    }
}

type ReleaseSnapshot = (String, i64, Vec<String>, Vec<(i64, String, String, u64)>);
pub(super) fn release_snapshot(
    release: &Value,
    assets: &Value,
    expected: &ReleaseExpectation,
) -> ControlResult<ReleaseSnapshot> {
    let id = expected
        .release_id
        .parse::<i64>()
        .map_err(|_| unavailable())?;
    let published = release["published_at"].as_str().ok_or_else(unavailable)?;
    let published = chrono::DateTime::parse_from_rfc3339(published)
        .map_err(|_| unavailable())?
        .timestamp_millis();
    let tag = release["tag_name"]
        .as_str()
        .filter(|p| !p.is_empty() && p.len() <= 1024)
        .ok_or_else(unavailable)?;
    if release["id"].as_i64() != Some(id)
        || release["draft"].as_bool() != Some(false)
        || release["prerelease"].as_bool() != Some(false)
        || published <= expected.authorized_at_ms
        || expected.authorized_at_ms <= 0
    {
        return Err(unavailable());
    }
    let assets = assets.as_array().ok_or_else(unavailable)?;
    if assets.is_empty() || assets.len() >= 100 {
        return Err(unavailable());
    }
    let mut digests = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut rows = Vec::new();
    for a in assets {
        let d = a["digest"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha256:"))
            .ok_or_else(unavailable)?;
        let id = a["id"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or_else(unavailable)?;
        let name = a["name"]
            .as_str()
            .filter(|n| !n.is_empty() && n.len() <= 1024)
            .ok_or_else(unavailable)?;
        let size = a["size"]
            .as_u64()
            .filter(|s| *s > 0)
            .ok_or_else(unavailable)?;
        if a["state"].as_str() != Some("uploaded")
            || d.len() != 64
            || !d
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || !digests.insert(d.to_string())
            || !ids.insert(id)
        {
            return Err(unavailable());
        }
        rows.push((id, name.to_owned(), d.to_owned(), size));
    }
    let actual: Vec<_> = digests.into_iter().collect();
    let wanted: BTreeSet<_> = expected.artifact_sha256.iter().cloned().collect();
    if expected.artifact_sha256.len() != wanted.len()
        || actual != wanted.into_iter().collect::<Vec<_>>()
    {
        return Err(unavailable());
    }
    rows.sort();
    Ok((tag.to_owned(), published, actual, rows))
}
