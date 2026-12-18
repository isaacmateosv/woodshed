//! Where models live on disk and how they get there. Nothing is fetched unless the caller asks
//! (the app and the CLI ask the user first). Every file, downloaded or copied in, is checked
//! against its pinned size and SHA-256 before it is moved into place, and again when loaded:
//! the bytes that were hashed are the bytes that get parsed.

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::StemError;
use crate::registry::ModelSpec;

pub struct ModelStore {
    dir: PathBuf,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks size and hash of model bytes against the pinned spec.
pub fn verify(spec: &ModelSpec, bytes: &[u8]) -> Result<(), StemError> {
    if bytes.len() as u64 != spec.bytes {
        return Err(StemError::Verify(format!("{} has {} bytes, expected {}", spec.file, bytes.len(), spec.bytes)));
    }
    let got = hex(&Sha256::digest(bytes));
    if got != spec.sha256 {
        return Err(StemError::Verify(format!("{} has SHA-256 {got}, expected {}", spec.file, spec.sha256)));
    }
    Ok(())
}

impl ModelStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        ModelStore { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, spec: &ModelSpec) -> PathBuf {
        self.dir.join(spec.file)
    }

    /// Present with the right size (the hash is checked on load).
    pub fn has(&self, spec: &ModelSpec) -> bool {
        std::fs::metadata(self.path(spec)).is_ok_and(|m| m.len() == spec.bytes)
    }

    /// Reads and verifies a model; the returned bytes are what was hashed.
    pub fn load(&self, spec: &ModelSpec) -> Result<Vec<u8>, StemError> {
        let p = self.path(spec);
        let len = std::fs::metadata(&p).map_err(|_| StemError::Missing(spec.file.into()))?.len();
        if len != spec.bytes {
            return Err(StemError::Verify(format!("{} has {len} bytes, expected {}", spec.file, spec.bytes)));
        }
        let bytes = std::fs::read(&p).map_err(|e| StemError::Io(p.display().to_string(), e))?;
        verify(spec, &bytes)?;
        Ok(bytes)
    }

    fn install(&self, spec: &ModelSpec, bytes: &[u8]) -> Result<PathBuf, StemError> {
        verify(spec, bytes)?;
        std::fs::create_dir_all(&self.dir).map_err(|e| StemError::Io(self.dir.display().to_string(), e))?;
        let dest = self.path(spec);
        let tmp = dest.with_extension("onnx.part");
        std::fs::write(&tmp, bytes).map_err(|e| StemError::Io(tmp.display().to_string(), e))?;
        std::fs::rename(&tmp, &dest).map_err(|e| StemError::Io(dest.display().to_string(), e))?;
        Ok(dest)
    }

    /// Copies a model the user already has (offline install), after verifying it.
    pub fn import(&self, spec: &ModelSpec, from: &Path) -> Result<PathBuf, StemError> {
        let len = std::fs::metadata(from).map_err(|e| StemError::Io(from.display().to_string(), e))?.len();
        if len != spec.bytes {
            return Err(StemError::Verify(format!("{} has {len} bytes, expected {}", from.display(), spec.bytes)));
        }
        let bytes = std::fs::read(from).map_err(|e| StemError::Io(from.display().to_string(), e))?;
        self.install(spec, &bytes)
    }

    /// Downloads a model over HTTPS from its pinned URL. Call only after the user agreed.
    /// `progress` gets (bytes so far, total).
    pub fn download(&self, spec: &ModelSpec, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, StemError> {
        use ureq::tls::{RootCerts, TlsConfig};
        if !spec.url.starts_with("https://") {
            return Err(StemError::Download("only HTTPS downloads are allowed".into()));
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .timeout_global(Some(std::time::Duration::from_secs(600)))
            .max_redirects(5)
            .build()
            .into();
        let resp = agent.get(spec.url).call().map_err(|e| StemError::Download(e.to_string()))?;
        let mut reader = resp.into_body().into_with_config().limit(spec.bytes + 1).reader();
        let mut bytes = Vec::with_capacity(spec.bytes as usize);
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = reader.read(&mut buf).map_err(|e| StemError::Download(e.to_string()))?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&buf[..n]);
            if bytes.len() as u64 > spec.bytes {
                return Err(StemError::Verify(format!("{} is larger than expected", spec.file)));
            }
            progress(bytes.len() as u64, spec.bytes);
        }
        self.install(spec, &bytes)
    }
}
