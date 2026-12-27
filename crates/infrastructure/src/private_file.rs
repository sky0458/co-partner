use std::{io::Read, path::Path};
pub(crate) fn read_private(path: &Path, secret: bool) -> Result<Vec<u8>, ()> {
    use std::os::unix::fs::MetadataExt;
    let uid = rustix::process::geteuid().as_raw();
    if !path.is_absolute() || path.canonicalize().map_err(|_| ())? != path {
        return Err(());
    }
    for (i, a) in path.ancestors().enumerate() {
        let m = std::fs::symlink_metadata(a).map_err(|_| ())?;
        if !(m.uid() == uid || m.uid() == 0)
            || (i == 0
                && (!m.is_file()
                    || m.nlink() != 1
                    || m.mode() & if secret { 0o077 } else { 0o022 } != 0))
            || (i > 0 && (!m.is_dir() || m.mode() & 0o022 != 0 && m.mode() & 0o1000 == 0))
        {
            return Err(());
        }
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| ())?
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.is_empty() || bytes.len() > 65536 {
        Err(())
    } else {
        Ok(bytes)
    }
}
