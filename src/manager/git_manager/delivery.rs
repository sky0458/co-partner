use super::*;
#[async_trait]
impl crate::manager::github_manager::TrustedDelivery for LocalGitManager {
    fn supports_mode(&self, mode: crate::contracts::v1::DeliveryMode) -> bool {
        mode == crate::contracts::v1::DeliveryMode::VerifiedMerge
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
    ) -> ControlResult<crate::manager::github_manager::ExternalDeliveryProof> {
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
            Ok(crate::manager::github_manager::ExternalDeliveryProof {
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
        _release_expected: &crate::manager::github_manager::ReleaseExpectation,
    ) -> ControlResult<crate::manager::github_manager::ExternalDeliveryProof> {
        Err(unverified())
    }
}
