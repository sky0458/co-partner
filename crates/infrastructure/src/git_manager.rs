//! Read-only Git manager bound to an explicitly trusted operator-configured local checkout.
//! No clone/fetch/push, remote calls, hooks, credentials, or commands from tool arguments.
use async_trait::async_trait;
use co_partner_contracts::v1::{ControlError, ControlResult, ErrorCode};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{process::Command, sync::Semaphore};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseProof {
    pub base_sha: String,
    pub target_sha: String,
}
#[async_trait]
pub trait TrustedGit: Send + Sync {
    async fn verify_base(
        &self,
        repository: &str,
        target_ref: &str,
        base: &str,
    ) -> ControlResult<BaseProof>;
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
fn oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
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
        Ok(Self {
            repository,
            checkout: path,
            slots: Arc::new(Semaphore::new(4)),
        })
    }
    async fn git(&self, args: &[&str]) -> ControlResult<String> {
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
        let result = tokio::time::timeout(Duration::from_secs(10), command.output())
            .await
            .map_err(|_| unverified())?
            .map_err(|_| unverified())?;
        if !result.status.success() || result.stdout.len() > 8192 {
            return Err(unverified());
        }
        Ok(String::from_utf8(result.stdout)
            .map_err(|_| unverified())?
            .trim()
            .into())
    }
}
#[async_trait]
impl TrustedGit for LocalGitManager {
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
        let _slot = self.slots.acquire().await.map_err(|_| unverified())?;
        let actual = self.git(&["rev-parse", "--show-toplevel"]).await?;
        if std::path::Path::new(&actual) != self.checkout {
            return Err(unverified());
        }
        let origin = self
            .git(&["config", "--local", "--get", "remote.origin.url"])
            .await?;
        if origin != repository {
            return Err(unverified());
        }
        let format = self.git(&["rev-parse", "--show-object-format"]).await?;
        if (format.as_str(), base.len()) != ("sha1", 40)
            && (format.as_str(), base.len()) != ("sha256", 64)
        {
            return Err(unverified());
        }
        if self.git(&["cat-file", "-t", base]).await? != "commit" {
            return Err(unverified());
        }
        let target = self
            .git(&[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{target_ref}^{{commit}}"),
            ])
            .await?;
        if !oid(&target) {
            return Err(unverified());
        }
        self.git(&["merge-base", "--is-ancestor", base, &target])
            .await?;
        // Ref or origin changed during observation: no stale proof.
        if self
            .git(&[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{target_ref}^{{commit}}"),
            ])
            .await?
            != target
            || self
                .git(&["config", "--local", "--get", "remote.origin.url"])
                .await?
                != repository
        {
            return Err(unverified());
        }
        Ok(BaseProof {
            base_sha: base.into(),
            target_sha: target,
        })
    }
}
