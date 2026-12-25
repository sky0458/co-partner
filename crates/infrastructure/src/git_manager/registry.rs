//! Operator-maintained registry. No network or Git arguments from HTTP paths.
//! A claimed execution owns one branch and directory. Removing a worktree never removes its ref.
use super::*;
use co_partner_contracts::v1::WorkspaceSpec;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileEntry {
    repository_url: String,
    checkout: PathBuf,
    workspace_root: PathBuf,
    projects: BTreeSet<String>,
}
struct Entry {
    git: LocalGitManager,
    root: PathBuf,
    projects: BTreeSet<String>,
    lock: tokio::sync::Mutex<()>,
}
pub struct LocalGitRegistry {
    entries: BTreeMap<String, Entry>,
    fallback: Option<LocalGitManager>,
}

fn root(p: &Path) -> ControlResult<()> {
    let uid = rustix::process::geteuid().as_raw();
    if !p.is_absolute() || p.canonicalize().map_err(|_| unverified())? != p {
        return Err(unverified());
    }
    for (i, a) in p.ancestors().enumerate() {
        let m = fs::symlink_metadata(a).map_err(|_| unverified())?;
        if !m.is_dir()
            || !(m.uid() == uid || m.uid() == 0)
            || (i == 0 && (m.uid() != uid || m.mode() & 0o077 != 0))
            || (m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0)
        {
            return Err(unverified());
        }
    }
    Ok(())
}
fn ids(r: &str) -> ControlResult<[&str; 3]> {
    let c: Vec<_> = r
        .strip_prefix("refs/heads/co-partner/")
        .ok_or_else(unverified)?
        .split('/')
        .collect();
    if c.len() != 3
        || c.iter()
            .any(|v| !Uuid::parse_str(v).is_ok_and(|x| x.hyphenated().to_string() == *v))
    {
        return Err(unverified());
    }
    Ok([c[0], c[1], c[2]])
}
impl LocalGitRegistry {
    pub fn load(path: &Path, fallback: Option<LocalGitManager>) -> ControlResult<Self> {
        let rows: Vec<FileEntry> = serde_json::from_slice(
            &crate::oauth_provider::read_private(path, false).map_err(|_| unverified())?,
        )
        .map_err(|_| unverified())?;
        if rows.is_empty() || rows.len() > 128 {
            return Err(unverified());
        }
        let mut entries = BTreeMap::new();
        let mut areas: Vec<PathBuf> = Vec::new();
        for row in rows {
            root(&row.workspace_root)?;
            if row.projects.is_empty()
                || row.projects.len() > 512
                || row.projects.iter().any(|p| Uuid::parse_str(p).is_err())
                || row.workspace_root.starts_with(&row.checkout)
                || row.checkout.starts_with(&row.workspace_root)
                || [&row.workspace_root, &row.checkout]
                    .iter()
                    .any(|a| areas.iter().any(|b| a.starts_with(b) || b.starts_with(a)))
            {
                return Err(unverified());
            }
            areas.extend([row.workspace_root.clone(), row.checkout.clone()]);
            let git = LocalGitManager::new(row.repository_url.clone(), row.checkout)?;
            if entries
                .insert(
                    row.repository_url,
                    Entry {
                        root: row.workspace_root,
                        git,
                        projects: row.projects,
                        lock: tokio::sync::Mutex::new(()),
                    },
                )
                .is_some()
            {
                return Err(unverified());
            }
        }
        Ok(Self { entries, fallback })
    }
    fn git(&self, r: &str) -> ControlResult<&LocalGitManager> {
        self.entries
            .get(r)
            .map(|e| &e.git)
            .or_else(|| self.fallback.as_ref().filter(|g| g.repository == r))
            .ok_or_else(unverified)
    }
    fn entry(&self, p: &str, r: &str) -> ControlResult<&Entry> {
        self.entries
            .get(r)
            .filter(|e| e.projects.contains(p))
            .ok_or_else(unverified)
    }
}
impl Entry {
    async fn verify_path(&self, path: &Path, r: &str, base: Option<&str>) -> ControlResult<()> {
        let s = path.to_str().ok_or_else(unverified)?;
        if path.canonicalize().map_err(|_| unverified())? != path || !path.is_dir() {
            return Err(unverified());
        }
        let gd = self
            .git
            .checkout
            .join(".git")
            .join("worktrees")
            .join(ids(r)?[2]);
        let index = fs::symlink_metadata(path.join(".git")).map_err(|_| unverified())?;
        if !index.is_file() || index.len() > 8192 {
            return Err(unverified());
        }
        if fs::read_to_string(path.join(".git"))
            .map_err(|_| unverified())?
            .trim()
            != format!("gitdir: {}", gd.display())
        {
            return Err(unverified());
        }
        if gd.canonicalize().map_err(|_| unverified())? != gd
            || fs::read_to_string(gd.join("gitdir"))
                .map_err(|_| unverified())?
                .trim()
                != path.join(".git").to_str().ok_or_else(unverified)?
        {
            return Err(unverified());
        }
        if self.git.git(&["-C", s, "symbolic-ref", "HEAD"]).await? != r {
            return Err(unverified());
        }
        if let Some(b) = base {
            self.git
                .git(&["-C", s, "merge-base", "--is-ancestor", b, "HEAD"])
                .await?;
        }
        Ok(())
    }
    fn host_lock(&self) -> ControlResult<fs::File> {
        root(&self.root)?;
        let file = fs::File::open(&self.root).map_err(|_| unverified())?;
        file.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => git_temporarily_unavailable(),
            _ => unverified(),
        })?;
        Ok(file)
    }
}
#[async_trait]
impl TrustedGit for LocalGitRegistry {
    fn manages_project(&self, p: &str) -> bool {
        self.entries.values().any(|e| e.projects.contains(p))
    }
    fn allows_binding(&self, p: &str, r: &str) -> bool {
        self.entry(p, r).is_ok()
    }
    async fn verify_base(&self, r: &str, t: &str, b: &str) -> ControlResult<BaseProof> {
        self.git(r)?.verify_base(r, t, b).await
    }
    async fn verify_candidate(
        &self,
        r: &str,
        t: &str,
        b: &str,
        w: &str,
        c: &str,
        d: &[String],
    ) -> ControlResult<CandidateProof> {
        self.git(r)?.verify_candidate(r, t, b, w, c, d).await
    }
    async fn prepare_workspace(&self, p: &str, s: &WorkspaceSpec) -> ControlResult<String> {
        let e = self.entry(p, &s.repository_url)?;
        let id = ids(&s.work_ref)?[2];
        let path = e.root.join(id);
        let pathstr = path.to_str().ok_or_else(unverified)?;
        let _lock = e.lock.lock().await;
        let _host = e.host_lock()?;
        e.git
            .verify_base(&s.repository_url, &s.target_ref, &s.base_sha)
            .await?;
        if !oid(&s.checkout_sha)
            || s.checkout_sha.len() != s.base_sha.len()
            || e.git.git(&["cat-file", "-t", &s.checkout_sha]).await? != "commit"
        {
            return Err(unverified());
        }
        e.git
            .git(&["merge-base", "--is-ancestor", &s.base_sha, &s.checkout_sha])
            .await?;
        match fs::symlink_metadata(&path) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                e.git
                    .git(&[
                        "worktree",
                        "add",
                        "--quiet",
                        "-b",
                        s.work_ref
                            .strip_prefix("refs/heads/")
                            .ok_or_else(unverified)?,
                        pathstr,
                        &s.checkout_sha,
                    ])
                    .await?;
            }
            Err(_) => return Err(unverified()),
        }
        e.verify_path(&path, &s.work_ref, Some(&s.checkout_sha))
            .await?;
        Ok(pathstr.into())
    }
    async fn retire_workspace(&self, p: &str, r: &str, w: &str) -> ControlResult<()> {
        let e = self.entry(p, r)?;
        let path = e.root.join(ids(w)?[2]);
        let _lock = e.lock.lock().await;
        let _host = e.host_lock()?;
        if matches!(fs::symlink_metadata(&path),Err(x) if x.kind()==std::io::ErrorKind::NotFound) {
            return Ok(());
        }
        e.verify_path(&path, w, None).await?;
        let s = path.to_str().ok_or_else(unverified)?;
        if !e
            .git
            .git_raw(
                &[
                    "-C",
                    s,
                    "status",
                    "--porcelain=v1",
                    "--untracked-files=all",
                    "--ignored=matching",
                ],
                65536,
            )
            .await?
            .is_empty()
        {
            return Err(unverified());
        }
        e.git.git(&["worktree", "remove", "--", s]).await?;
        Ok(())
    }
}
