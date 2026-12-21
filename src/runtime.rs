use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub fn private(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(path)
        .with_context(|| format!("creating {}", path.display()))?;
    Ok(())
}
pub fn save(path: &Path, data: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(data)?;
    file.persist(path)?;
    Ok(())
}

pub struct Paths {
    pub cache: PathBuf,
    pub models: PathBuf,
    pub retention_days: u32,
}
impl Paths {
    pub fn new(retention_days: u32) -> Result<Self> {
        if let Some(home) = std::env::var_os("CODEPARITY_HOME") {
            let p = PathBuf::from(home);
            ensure!(p.is_absolute(), "CODEPARITY_HOME must be absolute");
            return Ok(Self {
                cache: p.join("cache"),
                models: p.join("models"),
                retention_days,
            });
        }
        Ok(Self {
            retention_days,
            cache: dirs::cache_dir()
                .context("missing cache directory")?
                .join("codeparity"),
            models: dirs::data_local_dir()
                .context("missing data directory")?
                .join("codeparity/models"),
        })
    }
    pub(crate) fn open_lock(&self, name: &str) -> Result<File> {
        private(&self.cache)?;
        let f = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.cache.join(name))?;
        Ok(f)
    }
    pub fn lock(&self, name: &str) -> Result<File> {
        let f = self.open_lock(name)?;
        f.lock()?;
        Ok(f)
    }
}

/// Never load a library or start an experiment from the build machine's source
/// path after a binary has been packaged or copied to another system.
pub fn checkout() -> Option<&'static Path> {
    checkout_for(std::env::current_exe().ok()?)
}

fn checkout_for(executable: PathBuf) -> Option<&'static Path> {
    // macOS can report the launcher symlink installed by scripts/build.sh.
    // Resolve the executable, never a path relative to the repository being reviewed.
    #[cfg(unix)]
    let executable = executable.canonicalize().ok()?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = option_env!("CARGO_TARGET_DIR").unwrap_or("target");
    executable.starts_with(root.join(target)).then_some(root)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn checkout_follows_launchers_only_to_the_build_directory() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = dir.path().join("codeparity");
        symlink(std::env::current_exe().unwrap(), &launcher).unwrap();
        assert_eq!(
            checkout_for(launcher),
            Some(Path::new(env!("CARGO_MANIFEST_DIR")))
        );

        let copy = dir.path().join("copy");
        fs::write(&copy, []).unwrap();
        let build =
            tempfile::tempdir_in(std::env::current_exe().unwrap().parent().unwrap()).unwrap();
        let link = build.path().join("codeparity");
        symlink(copy, &link).unwrap();
        assert_eq!(checkout_for(link), None);
    }
}
