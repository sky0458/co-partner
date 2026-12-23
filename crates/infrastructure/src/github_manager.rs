//! Read-only, explicitly configured GitHub Actions authority.
//! No provider mutation, arbitrary URL, credential discovery or redirects.
use crate::evidence_manager::{
    CandidateFreshness, EvidenceExpectation, EvidenceProof, EvidenceScope, TrustedEvidence,
};
use async_trait::async_trait;
use co_partner_contracts::v1::{ControlError, ControlResult, ErrorCode};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

fn unavailable() -> ControlError {
    ControlError {
        code: ErrorCode::EvidenceUnverified,
        message: "The configured GitHub authority could not verify the exact current record."
            .into(),
        retryable: false,
        details: BTreeMap::new(),
    }
}
fn temporary() -> ControlError {
    ControlError {
        code: ErrorCode::ServiceUnavailable,
        message: "The configured GitHub authority is temporarily unavailable.".into(),
        retryable: true,
        details: BTreeMap::new(),
    }
}

#[async_trait]
trait GitHubJson: Send + Sync {
    async fn get(&self, segments: &[&str], query: &[(&str, String)]) -> ControlResult<Value>;
}
struct OfficialGitHub {
    client: reqwest::Client,
}
impl OfficialGitHub {
    fn new(token: Option<&str>) -> ControlResult<Self> {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::ACCEPT,
            reqwest::header::HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(
            "X-GitHub-Api-Version",
            reqwest::header::HeaderValue::from_static("2022-11-28"),
        );
        if let Some(value) = token {
            if value.is_empty()
                || value.len() > 4096
                || value.bytes().any(|b| b.is_ascii_whitespace())
            {
                return Err(unavailable());
            }
            let mut auth = reqwest::header::HeaderValue::from_str(&format!("Bearer {value}"))
                .map_err(|_| unavailable())?;
            auth.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, auth);
        }
        let client = reqwest::Client::builder()
            .default_headers(headers)
            .user_agent("co-partner-readonly-authority/1")
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| temporary())?;
        Ok(Self { client })
    }
}
#[async_trait]
impl GitHubJson for OfficialGitHub {
    async fn get(&self, segments: &[&str], query: &[(&str, String)]) -> ControlResult<Value> {
        let mut url = url::Url::parse("https://api.github.com/").map_err(|_| unavailable())?;
        {
            let mut path = url.path_segments_mut().map_err(|_| unavailable())?;
            path.clear();
            for segment in segments {
                if segment.is_empty()
                    || matches!(*segment, "." | "..")
                    || segment.contains(['\n', '\r', '\0'])
                {
                    return Err(unavailable());
                }
                path.push(segment);
            }
        }
        url.query_pairs_mut()
            .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        let mut res = self.client.get(url).send().await.map_err(|_| temporary())?;
        if res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS || res.status().is_server_error()
        {
            return Err(temporary());
        }
        if !res.status().is_success() {
            return Err(unavailable());
        }
        const LIMIT: usize = 2 * 1024 * 1024;
        if res.content_length().is_some_and(|n| n > LIMIT as u64) {
            return Err(unavailable());
        }
        let mut payload = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| temporary())? {
            if payload.len().saturating_add(chunk.len()) > LIMIT {
                return Err(unavailable());
            }
            payload.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&payload).map_err(|_| unavailable())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitHubWorkflowBinding {
    /// Canonical exact operator-approved repository.
    pub repository_url: String,
    pub repository_id: i64,
    pub workflow_id: i64,
    pub workflow_blob_sha: String,
    /// Trusted workflow file path, such as .github/workflows/ci.yml.
    pub workflow_path: String,
    pub source: String,
    pub check_key: String,
    pub allowed_events: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct RepoName {
    owner: String,
    name: String,
}
impl RepoName {
    fn parse(value: &str) -> ControlResult<Self> {
        let url = url::Url::parse(value).map_err(|_| unavailable())?;
        if url.scheme() != "https"
            || url.host_str() != Some("github.com")
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(unavailable());
        }
        let parts: Vec<_> = url.path().trim_start_matches('/').split('/').collect();
        if parts.len() != 2
            || parts.iter().any(|part| {
                part.is_empty()
                    || part.len() > 128
                    || matches!(*part, "." | "..")
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            })
            || parts[1].ends_with(".git")
            || value != format!("https://github.com/{}/{}", parts[0], parts[1])
        {
            return Err(unavailable());
        }
        Ok(Self {
            owner: parts[0].into(),
            name: parts[1].into(),
        })
    }
    fn full(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
struct RepositoryIdentity {
    id: i64,
    full_name: String,
}
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
struct WorkflowRun {
    id: i64,
    workflow_id: i64,
    run_number: i64,
    run_attempt: i64,
    head_sha: String,
    head_branch: String,
    created_at: String,
    path: String,
    event: String,
    status: String,
    conclusion: Option<String>,
    repository: RepositoryIdentity,
    head_repository: Option<RepositoryIdentity>,
}
#[derive(Deserialize)]
struct WorkflowRuns {
    total_count: usize,
    workflow_runs: Vec<WorkflowRun>,
}
fn oid(v: &str) -> bool {
    v.len() == 40
        && v.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

#[derive(Clone)]
pub struct GitHubEvidenceManager {
    api: Arc<dyn GitHubJson>,
    bindings: Vec<GitHubWorkflowBinding>,
    slots: Arc<tokio::sync::Semaphore>,
}
impl GitHubEvidenceManager {
    #[cfg(target_os = "linux")]
    pub fn load_bindings(path: &std::path::Path) -> ControlResult<Vec<GitHubWorkflowBinding>> {
        use std::{fs, io::Read, os::unix::fs::MetadataExt};
        if !path.is_absolute() || path.canonicalize().map_err(|_| unavailable())? != path {
            return Err(unavailable());
        }
        let uid = rustix::process::geteuid().as_raw();
        for ancestor in path.ancestors() {
            let m = fs::symlink_metadata(ancestor).map_err(|_| unavailable())?;
            if !(m.uid() == uid || m.uid() == 0)
                || m.mode() & 0o022 != 0 && (!m.is_dir() || m.mode() & 0o1000 == 0)
            {
                return Err(unavailable());
            }
            if ancestor == path {
                if !m.is_file() || m.nlink() != 1 {
                    return Err(unavailable());
                }
            } else if !m.is_dir() {
                return Err(unavailable());
            }
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(|_| unavailable())?
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| unavailable())?;
        if bytes.len() > 65536 {
            return Err(unavailable());
        }
        serde_json::from_slice(&bytes).map_err(|_| unavailable())
    }
    #[cfg(not(target_os = "linux"))]
    pub fn load_bindings(_: &std::path::Path) -> ControlResult<Vec<GitHubWorkflowBinding>> {
        Err(unavailable())
    }
    pub fn new(
        bindings: Vec<GitHubWorkflowBinding>,
        read_token: Option<&str>,
    ) -> ControlResult<Self> {
        Self::with_api(bindings, Arc::new(OfficialGitHub::new(read_token)?))
    }
    fn with_api(
        bindings: Vec<GitHubWorkflowBinding>,
        api: Arc<dyn GitHubJson>,
    ) -> ControlResult<Self> {
        if bindings.is_empty() || bindings.len() > 64 {
            return Err(unavailable());
        }
        let mut seen = BTreeSet::new();
        for b in &bindings {
            RepoName::parse(&b.repository_url)?;
            if b.repository_id <= 0
                || b.workflow_id <= 0
                || !oid(&b.workflow_blob_sha)
                || !b.workflow_path.starts_with(".github/workflows/")
                || b.workflow_path.split('/').count() != 3
                || b.workflow_path
                    .split('/')
                    .any(|p| p.is_empty() || matches!(p, "." | ".."))
                || b.workflow_path.contains(['\n', '\r', '\0', '@'])
                || b.workflow_path.len() > 512
                || b.source != format!("github-actions:{}", b.workflow_id)
                || b.check_key.is_empty()
                || b.check_key.len() > 128
                || b.allowed_events.is_empty()
                || b.allowed_events.len() > 2
                || b.allowed_events.iter().collect::<BTreeSet<_>>().len() != b.allowed_events.len()
                || b.allowed_events
                    .iter()
                    .any(|e| !matches!(e.as_str(), "push" | "workflow_dispatch"))
                || !seen.insert((
                    b.repository_url.clone(),
                    b.source.clone(),
                    b.check_key.clone(),
                ))
            {
                return Err(unavailable());
            }
        }
        Ok(Self {
            api,
            bindings,
            slots: Arc::new(tokio::sync::Semaphore::new(4)),
        })
    }
    fn binding(&self, scope: &EvidenceScope) -> Option<&GitHubWorkflowBinding> {
        if !matches!(scope.kind.as_str(), "CI" | "TEST")
            || !oid(&scope.candidate_sha)
            || scope.candidate_epoch <= 0
        {
            return None;
        }
        self.bindings.iter().find(|b| {
            b.repository_url == scope.repository_url
                && b.source == scope.source
                && b.check_key == scope.check_key
        })
    }
    fn fresh(run: &WorkflowRun, fresh: &CandidateFreshness) -> ControlResult<bool> {
        let branch = fresh
            .work_ref
            .strip_prefix("refs/heads/")
            .ok_or_else(unavailable)?;
        if fresh.created_at_ms <= 0
            || branch.is_empty()
            || run.head_branch != branch
            || run
                .path
                .split_once('@')
                .is_some_and(|(_, r)| r != branch && r != fresh.work_ref)
        {
            return Err(unavailable());
        }
        let created = chrono::DateTime::parse_from_rfc3339(&run.created_at)
            .map_err(|_| unavailable())?
            .timestamp_millis();
        Ok(created > fresh.created_at_ms)
    }
    fn proof(
        &self,
        b: &GitHubWorkflowBinding,
        scope: &EvidenceScope,
        run: WorkflowRun,
    ) -> ControlResult<EvidenceProof> {
        let repo = RepoName::parse(&b.repository_url)?;
        let path = run
            .path
            .split_once('@')
            .map_or(run.path.as_str(), |(p, _)| p);
        if run.id <= 0
            || run.workflow_id != b.workflow_id
            || run.head_sha != scope.candidate_sha
            || path != b.workflow_path
            || !b.allowed_events.contains(&run.event)
            || run.repository.id != b.repository_id
            || !run.repository.full_name.eq_ignore_ascii_case(&repo.full())
            || !run.head_repository.as_ref().is_some_and(|r| {
                r.id == b.repository_id && r.full_name.eq_ignore_ascii_case(&repo.full())
            })
            || !(1..524288).contains(&run.run_attempt)
            || run.run_number <= 0
        {
            return Err(unavailable());
        }
        let completed = run.status == "completed";
        let result = if completed {
            if run.conclusion.as_deref() == Some("success") {
                "PASS"
            } else {
                "FAIL"
            }
        } else {
            "UNKNOWN"
        };
        // GitHub workflow run_number is scoped to one workflow; run_attempt increases
        // per rerun. Reserve the low bit for terminal transition (queued/in-progress -> complete).
        let revision = run
            .run_number
            .checked_mul(1_048_576)
            .and_then(|n| n.checked_add(run.run_attempt * 2 + i64::from(completed)))
            .ok_or_else(unavailable)?;
        Ok(EvidenceProof {
            expectation: EvidenceExpectation {
                repository_url: scope.repository_url.clone(),
                project_id: scope.project_id.clone(),
                work_item_id: scope.work_item_id.clone(),
                candidate_sha: scope.candidate_sha.clone(),
                candidate_epoch: scope.candidate_epoch,
                kind: scope.kind.clone(),
                source: scope.source.clone(),
                check_key: scope.check_key.clone(),
                conclusion: result.into(),
                sha256: None,
            },
            provider_subject: format!(
                "github-actions:{}:{}:{}",
                b.repository_id, b.workflow_id, b.check_key
            ),
            provider_revision: revision,
            source_check_ref: format!("github-run:{}:{}", run.id, run.run_attempt),
        })
    }
    async fn verify_workflow(
        &self,
        scope: &EvidenceScope,
        b: &GitHubWorkflowBinding,
    ) -> ControlResult<()> {
        let repo = RepoName::parse(&b.repository_url)?;
        let mut segments = vec!["repos", &repo.owner, &repo.name, "contents"];
        segments.extend(b.workflow_path.split('/'));
        let data = self
            .api
            .get(&segments, &[("ref", scope.candidate_sha.clone())])
            .await?;
        if data["type"].as_str() != Some("file")
            || data["path"].as_str() != Some(b.workflow_path.as_str())
            || data["sha"].as_str() != Some(b.workflow_blob_sha.as_str())
        {
            return Err(unavailable());
        }
        Ok(())
    }
    async fn latest_one(
        &self,
        scope: &EvidenceScope,
        b: &GitHubWorkflowBinding,
        fresh: &CandidateFreshness,
    ) -> ControlResult<Option<EvidenceProof>> {
        let repo = RepoName::parse(&b.repository_url)?;
        let workflow = b.workflow_id.to_string();
        self.verify_workflow(scope, b).await?;
        let mut newest: Option<EvidenceProof> = None;
        for event in &b.allowed_events {
            let mut total = None;
            let mut seen = BTreeSet::new();
            let mut complete = false;
            for page in 1..=10 {
                let data = self
                    .api
                    .get(
                        &[
                            "repos",
                            &repo.owner,
                            &repo.name,
                            "actions",
                            "workflows",
                            &workflow,
                            "runs",
                        ],
                        &[
                            ("head_sha", scope.candidate_sha.clone()),
                            (
                                "branch",
                                fresh
                                    .work_ref
                                    .strip_prefix("refs/heads/")
                                    .ok_or_else(unavailable)?
                                    .into(),
                            ),
                            ("event", event.clone()),
                            ("per_page", "100".into()),
                            ("page", page.to_string()),
                        ],
                    )
                    .await?;
                let rows: WorkflowRuns = serde_json::from_value(data).map_err(|_| unavailable())?;
                if rows.total_count >= 1000
                    || total.is_some_and(|t| t != rows.total_count)
                    || rows.workflow_runs.len() > 100
                {
                    return Err(unavailable());
                }
                total = Some(rows.total_count);
                if rows.total_count == 0 {
                    if !rows.workflow_runs.is_empty() {
                        return Err(unavailable());
                    }
                    complete = true;
                    break;
                }
                for run in rows.workflow_runs {
                    if &run.event != event || !seen.insert(run.id) {
                        return Err(unavailable());
                    }
                    if !Self::fresh(&run, fresh)? {
                        continue;
                    }
                    let proof = self.proof(b, scope, run)?;
                    if let Some(prev) = newest.as_ref() {
                        if proof.provider_revision == prev.provider_revision && proof != *prev {
                            return Err(unavailable());
                        }
                        if proof.provider_revision > prev.provider_revision {
                            newest = Some(proof)
                        }
                    } else {
                        newest = Some(proof)
                    }
                }
                if seen.len() == rows.total_count {
                    complete = true;
                    break;
                }
                if seen.len() > rows.total_count || seen.len() != page * 100 {
                    return Err(unavailable());
                }
            }
            if !complete {
                return Err(unavailable());
            }
        }
        Ok(newest)
    }
}

#[async_trait]
impl TrustedEvidence for GitHubEvidenceManager {
    async fn verify(
        &self,
        _reference: &str,
        _expected: &EvidenceExpectation,
    ) -> ControlResult<EvidenceProof> {
        Err(unavailable())
    }
    async fn verify_fresh(
        &self,
        reference: &str,
        expected: &EvidenceExpectation,
        fresh: &CandidateFreshness,
    ) -> ControlResult<EvidenceProof> {
        tokio::time::timeout(Duration::from_secs(30), async {
            if expected.sha256.is_some() {
                return Err(unavailable());
            }
            let scope = EvidenceScope::from(expected);
            let binding = self.binding(&scope).ok_or_else(unavailable)?;
            let mut parts = reference.split(':');
            if parts.next() != Some("github-run") {
                return Err(unavailable());
            }
            let (Some(id), Some(attempt)) = (parts.next(), parts.next()) else {
                return Err(unavailable());
            };
            if parts.next().is_some()
                || id
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .map(|n| n.to_string())
                    .as_deref()
                    != Some(id)
                || attempt
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n > 0)
                    .map(|n| n.to_string())
                    .as_deref()
                    != Some(attempt)
            {
                return Err(unavailable());
            }
            let repo = RepoName::parse(&binding.repository_url)?;
            let _slot = self.slots.acquire().await.map_err(|_| temporary())?;
            self.verify_workflow(&scope, binding).await?;
            let data = self
                .api
                .get(
                    &[
                        "repos",
                        &repo.owner,
                        &repo.name,
                        "actions",
                        "runs",
                        id,
                        "attempts",
                        attempt,
                    ],
                    &[],
                )
                .await?;
            let run: WorkflowRun = serde_json::from_value(data).map_err(|_| unavailable())?;
            if !Self::fresh(&run, fresh)? {
                return Err(unavailable());
            }
            let proof = self.proof(binding, &scope, run)?;
            if proof.expectation != *expected || proof.source_check_ref != reference {
                return Err(unavailable());
            }
            Ok(proof)
        })
        .await
        .map_err(|_| temporary())?
    }
    async fn latest_fresh(
        &self,
        scopes: &[EvidenceScope],
        fresh: &CandidateFreshness,
    ) -> ControlResult<Vec<EvidenceProof>> {
        if scopes.len() > 1000 {
            return Err(unavailable());
        }
        tokio::time::timeout(Duration::from_secs(30), async {
            let _slot = self.slots.acquire().await.map_err(|_| temporary())?;
            let mut results = Vec::new();
            for scope in scopes {
                if let Some(binding) = self.binding(scope) {
                    let first = self.latest_one(scope, binding, fresh).await?;
                    let second = self.latest_one(scope, binding, fresh).await?;
                    if first != second {
                        let mut latest = first
                            .into_iter()
                            .chain(second)
                            .max_by_key(|p| p.provider_revision)
                            .ok_or_else(unavailable)?;
                        latest.expectation.conclusion = "CONFLICT".into();
                        latest.expectation.sha256 = None;
                        latest.source_check_ref = "trusted-source-conflict".into();
                        results.push(latest);
                    } else if let Some(proof) = second {
                        results.push(proof);
                    }
                }
            }
            Ok(results)
        })
        .await
        .map_err(|_| temporary())?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::VecDeque, sync::Mutex};
    struct Fixture {
        responses: Mutex<VecDeque<Value>>,
        calls: Mutex<Vec<Vec<String>>>,
    }
    #[async_trait]
    impl GitHubJson for Fixture {
        async fn get(&self, segments: &[&str], query: &[(&str, String)]) -> ControlResult<Value> {
            if segments.ends_with(&["workflows", "42", "runs"]) {
                assert_eq!(query.len(), 5);
                assert_eq!(query[0], ("head_sha", "a".repeat(40)));
                assert_eq!(query[1].0, "branch");
                assert!(!query[1].1.is_empty());
                assert_eq!(query[2].0, "event");
                assert!(matches!(query[2].1.as_str(), "push" | "workflow_dispatch"));
                assert_eq!(query[3], ("per_page", "100".into()));
                assert!(query[4]
                    .1
                    .parse::<u8>()
                    .is_ok_and(|v| (1..=10).contains(&v)));
            }
            self.calls
                .lock()
                .unwrap()
                .push(segments.iter().map(|s| s.to_string()).collect());
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(unavailable)
        }
    }
    fn binding() -> GitHubWorkflowBinding {
        GitHubWorkflowBinding {
            repository_url: "https://github.com/example/repo".into(),
            repository_id: 100,
            workflow_id: 42,
            workflow_blob_sha: "b".repeat(40),
            workflow_path: ".github/workflows/ci.yml".into(),
            source: "github-actions:42".into(),
            check_key: "ci".into(),
            allowed_events: vec!["push".into()],
        }
    }
    fn scope() -> EvidenceScope {
        EvidenceScope {
            repository_url: binding().repository_url,
            project_id: "project".into(),
            work_item_id: "item".into(),
            candidate_sha: "a".repeat(40),
            candidate_epoch: 1,
            kind: "CI".into(),
            source: "github-actions:42".into(),
            check_key: "ci".into(),
        }
    }
    fn run(id: i64, number: i64, attempt: i64, status: &str, conclusion: Option<&str>) -> Value {
        json!({"id":id,"workflow_id":42,"run_number":number,"run_attempt":attempt,"head_sha":"a".repeat(40),"head_branch":"work-test","created_at":"2026-12-24T00:00:10Z","path":".github/workflows/ci.yml@work-test","event":"push","status":status,"conclusion":conclusion,"repository":{"id":100,"full_name":"example/repo"},"head_repository":{"id":100,"full_name":"example/repo"}})
    }
    fn fresh() -> CandidateFreshness {
        CandidateFreshness {
            created_at_ms: chrono::DateTime::parse_from_rfc3339("2026-12-24T00:00:00Z")
                .unwrap()
                .timestamp_millis(),
            work_ref: "refs/heads/work-test".into(),
        }
    }
    fn workflow() -> Value {
        json!({"type":"file","path":".github/workflows/ci.yml","sha":"b".repeat(40)})
    }
    #[tokio::test]
    async fn newest_run_number_attempt_and_terminal_phase_are_authoritative() {
        let old = run(50, 1, 1, "completed", Some("success"));
        let pending = run(77, 2, 2, "in_progress", None);
        let failed = run(77, 2, 2, "completed", Some("failure"));
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                workflow(),
                json!({"total_count":2,"workflow_runs":[old.clone(),pending.clone()]}),
                workflow(),
                json!({"total_count":2,"workflow_runs":[old.clone(),pending]}),
                workflow(),
                json!({"total_count":2,"workflow_runs":[failed.clone(),old.clone()]}),
                workflow(),
                json!({"total_count":2,"workflow_runs":[failed.clone(),old]}),
                workflow(),
                failed,
            ])),
            calls: Mutex::new(vec![]),
        });
        let m = GitHubEvidenceManager::with_api(vec![binding()], api.clone()).unwrap();
        let s = scope();
        let first = m
            .latest_fresh(std::slice::from_ref(&s), &fresh())
            .await
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(first.expectation.conclusion, "UNKNOWN");
        let second = m
            .latest_fresh(std::slice::from_ref(&s), &fresh())
            .await
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(second.expectation.conclusion, "FAIL");
        assert!(second.provider_revision > first.provider_revision);
        assert_eq!(second.provider_subject, first.provider_subject);
        assert_eq!(
            m.verify_fresh("github-run:77:2", &second.expectation, &fresh())
                .await
                .unwrap(),
            second
        );
        assert_eq!(
            api.calls.lock().unwrap()[9],
            vec!["repos", "example", "repo", "actions", "runs", "77", "attempts", "2"]
        );
    }
    #[tokio::test]
    async fn same_sha_new_epoch_rejects_old_run_and_accepts_fresh_unique_branch() {
        let old = run(77, 2, 1, "completed", Some("success"));
        let mut new = run(78, 3, 1, "completed", Some("success"));
        new["created_at"] = json!("2026-12-24T00:00:30Z");
        new["head_branch"] = json!("work-new");
        new["path"] = json!(".github/workflows/ci.yml@work-new");
        let mut s = scope();
        s.candidate_epoch = 2;
        let fresh = CandidateFreshness {
            created_at_ms: chrono::DateTime::parse_from_rfc3339("2026-12-24T00:00:20Z")
                .unwrap()
                .timestamp_millis(),
            work_ref: "refs/heads/work-new".into(),
        };
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                workflow(),
                old,
                workflow(),
                json!({"total_count":1,"workflow_runs":[new.clone()]}),
                workflow(),
                json!({"total_count":1,"workflow_runs":[new]}),
            ])),
            calls: Mutex::new(vec![]),
        });
        let m = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
        let expected = EvidenceExpectation {
            repository_url: s.repository_url.clone(),
            project_id: s.project_id.clone(),
            work_item_id: s.work_item_id.clone(),
            candidate_sha: s.candidate_sha.clone(),
            candidate_epoch: s.candidate_epoch,
            kind: s.kind.clone(),
            source: s.source.clone(),
            check_key: s.check_key.clone(),
            conclusion: "PASS".into(),
            sha256: None,
        };
        assert!(m
            .verify_fresh("github-run:77:1", &expected, &fresh)
            .await
            .is_err());
        assert_eq!(
            m.latest_fresh(&[s], &fresh).await.unwrap()[0].expectation,
            expected
        );
    }
    #[tokio::test]
    async fn stable_complete_pagination_and_multi_event_change_fail_closed() {
        let page1: Vec<_> = (1..=100)
            .map(|i| run(i, i, 1, "completed", Some("success")))
            .collect();
        let last = run(101, 101, 1, "completed", Some("failure"));
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                workflow(),
                json!({"total_count":101,"workflow_runs":page1.clone()}),
                json!({"total_count":101,"workflow_runs":[last.clone()]}),
                workflow(),
                json!({"total_count":101,"workflow_runs":page1}),
                json!({"total_count":101,"workflow_runs":[last]}),
            ])),
            calls: Mutex::new(vec![]),
        });
        let m = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
        assert_eq!(
            m.latest_fresh(&[scope()], &fresh()).await.unwrap()[0]
                .expectation
                .conclusion,
            "FAIL"
        );
        let a = run(2, 2, 1, "completed", Some("success"));
        let mut b = run(3, 3, 1, "completed", Some("failure"));
        b["event"] = json!("workflow_dispatch");
        let mut binding = binding();
        binding.allowed_events.push("workflow_dispatch".into());
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                workflow(),
                json!({"total_count":1,"workflow_runs":[a.clone()]}),
                json!({"total_count":0,"workflow_runs":[]}),
                workflow(),
                json!({"total_count":1,"workflow_runs":[a]}),
                json!({"total_count":1,"workflow_runs":[b]}),
            ])),
            calls: Mutex::new(vec![]),
        });
        let m = GitHubEvidenceManager::with_api(vec![binding], api).unwrap();
        assert_eq!(
            m.latest_fresh(&[scope()], &fresh()).await.unwrap()[0]
                .expectation
                .conclusion,
            "CONFLICT"
        );
    }
    #[tokio::test]
    async fn exact_external_merge_tree_and_release_digest_observation() {
        let base = "a".repeat(40);
        let candidate = "b".repeat(40);
        let merge = "c".repeat(40);
        let tree = "d".repeat(40);
        let identity = json!({"id":100,"full_name":"example/repo"});
        let target = json!({"ref":"refs/heads/main","object":{"type":"commit","sha":merge}});
        let candidate_commit =
            json!({"sha":candidate,"tree":{"sha":tree},"parents":[{"sha":base}]});
        let merged =
            json!({"sha":merge,"tree":{"sha":tree},"parents":[{"sha":base},{"sha":candidate}]});
        let ancestry = json!({"status":"ahead","merge_base_commit":{"sha":base}});
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                identity.clone(),
                target.clone(),
                candidate_commit.clone(),
                merged.clone(),
                ancestry.clone(),
                target.clone(),
            ])),
            calls: Mutex::new(vec![]),
        });
        let m = GitHubDeliveryManager::with_api(&[binding()], api).unwrap();
        assert_eq!(
            m.observe_merge(
                &scope().repository_url,
                "refs/heads/main",
                &base,
                &candidate
            )
            .await
            .unwrap()
            .observed_sha,
            merge
        );
        let mut conflict = merged.clone();
        conflict["tree"]["sha"] = json!("e".repeat(40));
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                identity.clone(),
                target.clone(),
                candidate_commit.clone(),
                conflict,
            ])),
            calls: Mutex::new(vec![]),
        });
        let m = GitHubDeliveryManager::with_api(&[binding()], api).unwrap();
        assert!(m
            .observe_merge(
                &scope().repository_url,
                "refs/heads/main",
                &base,
                &candidate
            )
            .await
            .is_err());
        let tag = json!({"ref":"refs/tags/v1","object":{"type":"commit","sha":candidate}});
        let digest = "f".repeat(64);
        let release = json!({"id":123,"draft":false,"prerelease":false,"published_at":"2026-12-24T00:00:30Z","tag_name":"v1"});
        let assets = json!([{"id":1,"name":"app.bin","size":10,"state":"uploaded","digest":format!("sha256:{digest}")}]);
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                identity.clone(),
                target.clone(),
                candidate_commit,
                merged,
                ancestry,
                target.clone(),
                identity,
                release.clone(),
                assets.clone(),
                tag.clone(),
                release,
                assets,
                target,
                tag,
            ])),
            calls: Mutex::new(vec![]),
        });
        let m = GitHubDeliveryManager::with_api(&[binding()], api).unwrap();
        let proof = m
            .observe_release(
                &scope().repository_url,
                "refs/heads/main",
                &base,
                &candidate,
                &ReleaseExpectation {
                    release_id: "123".into(),
                    authorized_at_ms: fresh().created_at_ms,
                    artifact_sha256: vec![digest.clone()],
                },
            )
            .await
            .unwrap();
        assert_eq!(proof.artifact_digests, vec![digest]);
        assert_eq!(proof.provider_ref, "github-release:123");
    }
    #[test]
    fn release_snapshot_requires_fresh_exact_approved_assets() {
        let want = ReleaseExpectation {
            release_id: "123".into(),
            authorized_at_ms: fresh().created_at_ms,
            artifact_sha256: vec!["f".repeat(64)],
        };
        let release = json!({"id":123,"draft":false,"prerelease":false,"published_at":"2026-12-24T00:00:30Z","tag_name":"v1"});
        let asset = json!({"id":1,"name":"app.bin","size":10,"state":"uploaded","digest":format!("sha256:{}","f".repeat(64))});
        assert!(release_snapshot(&release, &json!([asset.clone()]), &want).is_ok());
        let mut old = release.clone();
        old["published_at"] = json!("2026-12-23T23:59:59Z");
        assert!(release_snapshot(&old, &json!([asset.clone()]), &want).is_err());
        let mut wrong = asset.clone();
        wrong["digest"] = json!(format!("sha256:{}", "e".repeat(64)));
        wrong["id"] = json!(2);
        assert!(release_snapshot(&release, &json!([wrong.clone()]), &want).is_err());
        assert!(release_snapshot(&release, &json!([asset.clone(), wrong]), &want).is_err());
        assert!(release_snapshot(&release, &json!([]), &want).is_err());
        let mut changed = asset.clone();
        changed["name"] = json!("different.bin");
        assert_ne!(
            release_snapshot(&release, &json!([asset]), &want).unwrap(),
            release_snapshot(&release, &json!([changed]), &want).unwrap()
        );
    }
    #[tokio::test]
    async fn reject_mutated_workflow_and_recreated_repository() {
        let mut modified = workflow();
        modified["sha"] = json!("c".repeat(40));
        let mut reused_name = run(77, 2, 1, "completed", Some("success"));
        reused_name["repository"]["id"] = json!(101);
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                modified,
                workflow(),
                json!({"total_count":1,"workflow_runs":[reused_name]}),
            ])),
            calls: Mutex::new(vec![]),
        });
        let manager = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
        assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
        assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
    }
    #[tokio::test]
    async fn reject_foreign_repo_wrong_path_missing_page_and_caller_selected_scope() {
        let mut wrong = run(77, 2, 1, "completed", Some("success"));
        wrong["head_repository"]["full_name"] = json!("fork/repo");
        let api = Arc::new(Fixture {
            responses: Mutex::new(VecDeque::from([
                workflow(),
                json!({"total_count":1,"workflow_runs":[wrong]}),
                workflow(),
                json!({"total_count":101,"workflow_runs":[run(77,2,1,"completed",Some("success"))]}),
            ])),
            calls: Mutex::new(vec![]),
        });
        let manager = GitHubEvidenceManager::with_api(vec![binding()], api).unwrap();
        assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
        assert!(manager.latest_fresh(&[scope()], &fresh()).await.is_err());
        let mut out = scope();
        out.repository_url = "https://evil.invalid/user/repo".into();
        assert!(manager
            .latest_fresh(&[out], &fresh())
            .await
            .unwrap()
            .is_empty());
        assert!(RepoName::parse("https://github.com/example/../repo").is_err());
    }
}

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
    fn supports_mode(&self, mode: co_partner_contracts::v1::DeliveryMode) -> bool;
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
    fn with_api(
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
    fn supports_mode(&self, mode: co_partner_contracts::v1::DeliveryMode) -> bool {
        matches!(
            mode,
            co_partner_contracts::v1::DeliveryMode::VerifiedMerge
                | co_partner_contracts::v1::DeliveryMode::VerifiedRelease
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
fn release_snapshot(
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
