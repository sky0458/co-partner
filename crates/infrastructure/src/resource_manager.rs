//! Trusted deployment registry of canonical globally shared resource identities.
//! No aliases or user-created mapping: explicit project allowlist for each stable physical key.
use co_partner_contracts::v1::{ControlError, ControlResult, ErrorCode};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
#[derive(Clone, Debug)]
pub struct TrustedResourceManager {
    entries: BTreeMap<String, BTreeSet<String>>,
}
fn invalid() -> ControlError {
    ControlError {
        code: ErrorCode::Forbidden,
        message: "Trusted global resource registry is invalid or unavailable.".into(),
        retryable: false,
        details: Default::default(),
    }
}
fn project_id(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit() && !b.is_ascii_uppercase()
            }
        })
}
fn global_key(s: &str) -> bool {
    s.strip_prefix("global:").is_some_and(|v| {
        !v.is_empty()
            && v.len() <= 128
            && v.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'-' | b'_' | b'.' | b':')
            })
    })
}
impl TrustedResourceManager {
    #[cfg(target_os = "linux")]
    pub fn load(path: &Path) -> ControlResult<Self> {
        use std::{fs, io::Read, os::unix::fs::MetadataExt};
        let uid = rustix::process::geteuid().as_raw();
        if !path.is_absolute() || path.canonicalize().map_err(|_| invalid())? != path {
            return Err(invalid());
        }
        for p in path.ancestors() {
            let m = fs::symlink_metadata(p).map_err(|_| invalid())?;
            if !(m.uid() == uid || m.uid() == 0)
                || m.mode() & 0o022 != 0 && (!m.is_dir() || m.mode() & 0o1000 == 0)
            {
                return Err(invalid());
            }
            if p == path {
                if !m.is_file() || m.nlink() != 1 {
                    return Err(invalid());
                }
            } else if !m.is_dir() {
                return Err(invalid());
            }
        }
        let mut bytes = Vec::new();
        fs::File::open(path)
            .map_err(|_| invalid())?
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| invalid())?;
        if bytes.len() > 65536 {
            return Err(invalid());
        }
        let config: BTreeMap<String, Vec<String>> =
            serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        Self::from_config(config)
    }
    #[cfg(not(target_os = "linux"))]
    pub fn load(_: &Path) -> ControlResult<Self> {
        Err(invalid())
    }
    fn from_config(config: BTreeMap<String, Vec<String>>) -> ControlResult<Self> {
        if config.is_empty() || config.len() > 256 {
            return Err(invalid());
        }
        let mut entries = BTreeMap::new();
        for (key, projects) in config {
            let ids: BTreeSet<_> = projects.iter().cloned().collect();
            if !global_key(&key)
                || projects.is_empty()
                || projects.len() > 256
                || ids.len() != projects.len()
                || projects.iter().any(|p| !project_id(p))
            {
                return Err(invalid());
            }
            entries.insert(key, ids);
        }
        Ok(Self { entries })
    }
    pub fn permits(&self, project: &str, key: &str) -> bool {
        self.entries
            .get(key)
            .is_some_and(|ids| ids.contains(project))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_stable_scope_and_membership_only() {
        let a = "00000000-0000-4000-8000-000000000001";
        let b = "00000000-0000-4000-8000-000000000002";
        let c = "00000000-0000-4000-8000-000000000003";
        let manager = TrustedResourceManager::from_config(BTreeMap::from([(
            "global:shared-target".into(),
            vec![a.into(), b.into()],
        )]))
        .unwrap();
        assert!(
            manager.permits(a, "global:shared-target")
                && manager.permits(b, "global:shared-target")
        );
        assert!(
            !manager.permits(c, "global:shared-target")
                && !manager.permits(a, "global:other")
                && !manager.permits(a, "global:SHARED-TARGET")
        );
        assert!(TrustedResourceManager::from_config(BTreeMap::from([(
            "global:shared-target".into(),
            vec!["invalid".into()]
        )]))
        .is_err());
    }
}
