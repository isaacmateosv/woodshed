//! Where models live on disk and how they get there. Nothing is fetched unless the caller asks
//! (the app and the CLI ask the user first). Every file, downloaded or copied in, is checked
//! against its pinned size and SHA-256 before it is moved into place, and again when loaded:
//! the bytes that were hashed are the bytes that get parsed.
//!
//! The onnxruntime library is the one native file: it is unpacked from Microsoft's release
//! archive (itself pinned) and pinned on its own, and re-hashed right before it is loaded.

use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::StemError;
use crate::registry::{ORT_VERSION, Pinned, RuntimeSpec};

pub struct ModelStore {
    dir: PathBuf,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn io(p: &Path) -> impl FnOnce(std::io::Error) -> StemError + '_ {
    move |e| StemError::Io(p.display().to_string(), e)
}

/// Checks size and hash of a file's bytes against its pin.
pub fn verify(spec: &(impl Pinned + ?Sized), bytes: &[u8]) -> Result<(), StemError> {
    if bytes.len() as u64 != spec.bytes() {
        return Err(StemError::Verify(format!("{} has {} bytes, expected {}", spec.file(), bytes.len(), spec.bytes())));
    }
    let got = hex(&Sha256::digest(bytes));
    if got != spec.sha256() {
        return Err(StemError::Verify(format!("{} has SHA-256 {got}, expected {}", spec.file(), spec.sha256())));
    }
    Ok(())
}

/// Reads a file whose size must match, without reading more than that.
fn read_sized(p: &Path, want: u64, missing: &str) -> Result<Vec<u8>, StemError> {
    let len = std::fs::metadata(p).map_err(|_| StemError::Missing(missing.into()))?.len();
    if len != want {
        return Err(StemError::Verify(format!("{} has {len} bytes, expected {want}", p.display())));
    }
    std::fs::read(p).map_err(io(p))
}

/// Writes next to the destination, then renames into place.
fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), StemError> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(io(dir))?;
    }
    let mut tmp = dest.as_os_str().to_owned();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes).map_err(io(&tmp))?;
    std::fs::rename(&tmp, dest).map_err(io(dest))
}

/// Downloads a pinned file over HTTPS, refusing anything larger than the pin. Not verified yet.
fn fetch(spec: &(impl Pinned + ?Sized), progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, StemError> {
    use ureq::tls::{RootCerts, TlsConfig};
    if !spec.url().starts_with("https://") {
        return Err(StemError::Download("only HTTPS downloads are allowed".into()));
    }
    if spec.bytes() == 0 {
        return Err(StemError::Download(format!("{} is not available for download yet", spec.file())));
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .timeout_global(Some(std::time::Duration::from_secs(1800)))
        .max_redirects(5)
        .build()
        .into();
    let resp = agent.get(spec.url()).call().map_err(|e| StemError::Download(e.to_string()))?;
    let mut reader = resp.into_body().into_with_config().limit(spec.bytes() + 1).reader();
    let mut bytes = Vec::with_capacity(spec.bytes() as usize);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = reader.read(&mut buf).map_err(|e| StemError::Download(e.to_string()))?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        if bytes.len() as u64 > spec.bytes() {
            return Err(StemError::Verify(format!("{} is larger than expected", spec.file())));
        }
        progress(bytes.len() as u64, spec.bytes());
    }
    Ok(bytes)
}

/// Pulls one named file out of a release archive (.tgz or .zip), reading at most `limit` bytes of it.
fn unpack_member(archive: &[u8], name: &str, zip: bool, limit: u64) -> Result<Vec<u8>, StemError> {
    let bad = |e: &dyn std::fmt::Display| StemError::Verify(format!("cannot read the runtime archive: {e}"));
    let mut out = Vec::new();
    if zip {
        let mut z = zip::ZipArchive::new(std::io::Cursor::new(archive)).map_err(|e| bad(&e))?;
        let f = z.by_name(name).map_err(|e| bad(&e))?;
        f.take(limit + 1).read_to_end(&mut out).map_err(|e| bad(&e))?;
    } else {
        let mut t = tar::Archive::new(flate2::read::GzDecoder::new(archive));
        let mut found = false;
        for e in t.entries().map_err(|e| bad(&e))? {
            let e = e.map_err(|e| bad(&e))?;
            if e.header().entry_type().is_file() && e.path().map_err(|e| bad(&e))?.to_str() == Some(name) {
                e.take(limit + 1).read_to_end(&mut out).map_err(|e| bad(&e))?;
                found = true;
                break;
            }
        }
        if !found {
            return Err(bad(&format!("{name} is missing")));
        }
    }
    Ok(out)
}

impl ModelStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        ModelStore { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, spec: &(impl Pinned + ?Sized)) -> PathBuf {
        self.dir.join(spec.file())
    }

    /// Present with the right size (the hash is checked on load).
    pub fn has(&self, spec: &(impl Pinned + ?Sized)) -> bool {
        spec.bytes() > 0 && std::fs::metadata(self.path(spec)).is_ok_and(|m| m.len() == spec.bytes())
    }

    /// Reads and verifies a model; the returned bytes are what was hashed.
    pub fn load(&self, spec: &(impl Pinned + ?Sized)) -> Result<Vec<u8>, StemError> {
        let bytes = read_sized(&self.path(spec), spec.bytes(), spec.file())?;
        verify(spec, &bytes)?;
        Ok(bytes)
    }

    fn install(&self, spec: &(impl Pinned + ?Sized), bytes: &[u8]) -> Result<PathBuf, StemError> {
        verify(spec, bytes)?;
        let dest = self.path(spec);
        write_atomic(&dest, bytes)?;
        Ok(dest)
    }

    /// Copies a model the user already has (offline install), after verifying it.
    pub fn import(&self, spec: &(impl Pinned + ?Sized), from: &Path) -> Result<PathBuf, StemError> {
        let bytes = read_sized(from, spec.bytes(), spec.file())?;
        self.install(spec, &bytes)
    }

    /// Downloads a model over HTTPS from its pinned URL. Call only after the user agreed.
    /// `progress` gets (bytes so far, total).
    pub fn download(&self, spec: &(impl Pinned + ?Sized), progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, StemError> {
        let bytes = fetch(spec, progress)?;
        self.install(spec, &bytes)
    }

    // ---- the inference runtime ----

    pub fn runtime_path(&self, rt: &RuntimeSpec) -> PathBuf {
        self.dir.join(format!("onnxruntime-{ORT_VERSION}-{}", rt.platform)).join(rt.lib.file)
    }

    pub fn has_runtime(&self, rt: &RuntimeSpec) -> bool {
        std::fs::metadata(self.runtime_path(rt)).is_ok_and(|m| m.len() == rt.lib.bytes)
    }

    fn install_runtime_archive(&self, rt: &RuntimeSpec, archive: &[u8]) -> Result<PathBuf, StemError> {
        verify(&rt.archive, archive)?;
        let lib = unpack_member(archive, rt.member, rt.archive.file.ends_with(".zip"), rt.lib.bytes)?;
        verify(&rt.lib, &lib)?;
        let dest = self.runtime_path(rt);
        write_atomic(&dest, &lib)?;
        Ok(dest)
    }

    /// Installs the runtime from Microsoft's release archive, or from the bare library.
    pub fn import_runtime(&self, rt: &RuntimeSpec, from: &Path) -> Result<PathBuf, StemError> {
        let len = std::fs::metadata(from).map_err(io(from))?.len();
        if len == rt.lib.bytes {
            let lib = read_sized(from, rt.lib.bytes, rt.lib.file)?;
            verify(&rt.lib, &lib)?;
            let dest = self.runtime_path(rt);
            write_atomic(&dest, &lib)?;
            return Ok(dest);
        }
        let archive = read_sized(from, rt.archive.bytes, rt.archive.file)?;
        self.install_runtime_archive(rt, &archive)
    }

    /// Downloads the runtime's release archive and unpacks the library. Call only after the user agreed.
    pub fn download_runtime(&self, rt: &RuntimeSpec, progress: &mut dyn FnMut(u64, u64)) -> Result<PathBuf, StemError> {
        let archive = fetch(&rt.archive, progress)?;
        self.install_runtime_archive(rt, &archive)
    }

    /// Hashes the installed library and returns its path, ready to be loaded.
    pub fn verified_runtime(&self, rt: &RuntimeSpec) -> Result<PathBuf, StemError> {
        let p = self.runtime_path(rt);
        let lib = read_sized(&p, rt.lib.bytes, "the onnxruntime library")?;
        verify(&rt.lib, &lib)?;
        Ok(p)
    }
}
