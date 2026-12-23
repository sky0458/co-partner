//! Read-only, explicitly configured GitHub Actions authority.
//! No provider mutation, arbitrary URL, credential discovery or redirects.
use crate::evidence_manager::{EvidenceExpectation, EvidenceProof, EvidenceScope, TrustedEvidence};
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
                            ("event", event.clone()),
                            ("per_page", "100".into()),
                            ("page", page.to_string()),
                        ],
                    )
                    .await?;
                let rows: WorkflowRuns = serde_json::from_value(data).map_err(|_| unavailable())?;
                if rows.total_count > 1000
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
        reference: &str,
        expected: &EvidenceExpectation,
    ) -> ControlResult<EvidenceProof> {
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
        let proof = self.proof(binding, &scope, run)?;
        if proof.expectation != *expected || proof.source_check_ref != reference {
            return Err(unavailable());
        }
        Ok(proof)
    }
    async fn latest(&self, scopes: &[EvidenceScope]) -> ControlResult<Vec<EvidenceProof>> {
        if scopes.len() > 1000 {
            return Err(unavailable());
        }
        tokio::time::timeout(Duration::from_secs(30), async {
            let _slot = self.slots.acquire().await.map_err(|_| temporary())?;
            let mut results = Vec::new();
            for scope in scopes {
                if let Some(binding) = self.binding(scope) {
                    if let Some(proof) = self.latest_one(scope, binding).await? {
                        results.push(proof)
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
        async fn get(&self, segments: &[&str], _: &[(&str, String)]) -> ControlResult<Value> {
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
        json!({"id":id,"workflow_id":42,"run_number":number,"run_attempt":attempt,"head_sha":"a".repeat(40),"path":".github/workflows/ci.yml@main","event":"push","status":status,"conclusion":conclusion,"repository":{"id":100,"full_name":"example/repo"},"head_repository":{"id":100,"full_name":"example/repo"}})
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
                json!({"total_count":2,"workflow_runs":[old.clone(),pending]}),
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
            .latest(std::slice::from_ref(&s))
            .await
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(first.expectation.conclusion, "UNKNOWN");
        let second = m
            .latest(std::slice::from_ref(&s))
            .await
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(second.expectation.conclusion, "FAIL");
        assert!(second.provider_revision > first.provider_revision);
        assert_eq!(second.provider_subject, first.provider_subject);
        assert_eq!(
            m.verify("github-run:77:2", &second.expectation)
                .await
                .unwrap(),
            second
        );
        assert_eq!(
            api.calls.lock().unwrap()[5],
            vec!["repos", "example", "repo", "actions", "runs", "77", "attempts", "2"]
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
        assert!(manager.latest(&[scope()]).await.is_err());
        assert!(manager.latest(&[scope()]).await.is_err());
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
        assert!(manager.latest(&[scope()]).await.is_err());
        assert!(manager.latest(&[scope()]).await.is_err());
        let mut out = scope();
        out.repository_url = "https://evil.invalid/user/repo".into();
        assert!(manager.latest(&[out]).await.unwrap().is_empty());
        assert!(RepoName::parse("https://github.com/example/../repo").is_err());
    }
}
