//! "Is there a newer Woodshed?" One anonymous request to GitHub's public API for the latest
//! release, made only when the user allows it. Nothing about the user or their music is sent,
//! and nothing is installed: the answer is a button that opens the download in the browser.

use std::io::Read;
use std::time::Duration;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const API: &str = "https://api.github.com/repos/isaacmateosv/woodshed/releases/latest";
/// Every link the app opens must start here: the API's answer is data, never trusted as a URL.
const DOWNLOADS: &str = "https://github.com/isaacmateosv/woodshed/releases/download/";
const RELEASES: &str = "https://github.com/isaacmateosv/woodshed/releases/";
pub const LATEST_PAGE: &str = "https://github.com/isaacmateosv/woodshed/releases/latest";
/// A release description is a few kilobytes; anything far bigger is not an answer we want.
const MAX_BYTES: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    /// the release page ("What's new")
    pub page: String,
    /// the installer for this system, when the release has one
    pub download: Option<String>,
}

/// `v1.2.3` or `1.2.3` to numbers; pre-releases (`1.2.3-beta`) are not offered.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v');
    if s.contains(['-', '+']) {
        return None;
    }
    let mut it = s.split('.').map(|p| p.parse::<u64>().ok());
    let v = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(v)
}

/// The installer this copy of Woodshed was installed from (release file names carry no version,
/// so `releases/latest/download/NAME` always gives the newest one).
pub fn asset_for_this_system() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => Some("Woodshed-windows-x64-setup.exe"),
        ("macos", _) => Some("Woodshed-macos.dmg"),
        // an AppImage says so in its environment; anything else came from the .deb
        ("linux", "x86_64") if std::env::var_os("APPIMAGE").is_some() => Some("Woodshed-linux-x86_64.AppImage"),
        ("linux", "x86_64") => Some("woodshed-linux-amd64.deb"),
        _ => None,
    }
}

/// Reads GitHub's answer. `Ok(None)` means this copy is up to date.
pub fn from_json(body: &str, current: &str, asset: Option<&str>) -> Result<Option<Update>, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|_| "GitHub's answer was not readable".to_string())?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let tag = v["tag_name"].as_str().ok_or("GitHub's answer has no version")?;
    let (Some(latest), Some(mine)) = (parse_version(tag), parse_version(current)) else { return Ok(None) };
    if latest <= mine {
        return Ok(None);
    }
    let page = v["html_url"].as_str().filter(|u| u.starts_with(RELEASES)).unwrap_or(LATEST_PAGE).to_string();
    let download = asset.and_then(|name| {
        v["assets"].as_array()?.iter().find_map(|a| {
            let url = a["browser_download_url"].as_str()?;
            (a["name"].as_str()? == name && url.starts_with(DOWNLOADS) && url.ends_with(&format!("/{name}"))).then(|| url.to_string())
        })
    });
    Ok(Some(Update { version: format!("{}.{}.{}", latest.0, latest.1, latest.2), page, download }))
}

/// Asks GitHub. Blocking: call it from a worker thread.
pub fn check() -> Result<Option<Update>, String> {
    use ureq::tls::{RootCerts, TlsConfig};
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
        .timeout_global(Some(Duration::from_secs(15)))
        .max_redirects(3)
        // GitHub requires a user agent; this one says only what is asking
        .user_agent(concat!("Woodshed/", env!("CARGO_PKG_VERSION")))
        .build()
        .into();
    let resp = agent.get(API).header("Accept", "application/vnd.github+json").call().map_err(|e| match e {
        ureq::Error::StatusCode(404) => "No release is published yet.".to_string(),
        ureq::Error::StatusCode(403 | 429) => "GitHub is busy right now. Try again later.".to_string(),
        _ => "Could not reach GitHub. Check your internet connection.".to_string(),
    })?;
    let mut body = String::new();
    resp.into_body()
        .into_with_config()
        .limit(MAX_BYTES)
        .reader()
        .take(MAX_BYTES)
        .read_to_string(&mut body)
        .map_err(|_| "GitHub's answer was cut short.".to_string())?;
    from_json(&body, CURRENT, asset_for_this_system())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, pre: bool, assets: &[(&str, &str)]) -> String {
        serde_json::json!({
            "tag_name": tag, "prerelease": pre, "draft": false,
            "html_url": format!("https://github.com/isaacmateosv/woodshed/releases/tag/{tag}"),
            "assets": assets.iter().map(|(n, u)| serde_json::json!({"name": n, "browser_download_url": u})).collect::<Vec<_>>(),
        })
        .to_string()
    }

    const DMG: &str = "https://github.com/isaacmateosv/woodshed/releases/download/v0.2.0/Woodshed-macos.dmg";

    #[test]
    fn versions_compare_as_numbers() {
        assert_eq!(parse_version("v0.10.2"), Some((0, 10, 2)));
        assert!(parse_version("v0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version("v0.1.0-preview.2"), None);
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn a_newer_release_offers_this_systems_installer() {
        let body = release(
            "v0.2.0",
            false,
            &[("Woodshed-macos.dmg", DMG), ("other.zip", "https://github.com/isaacmateosv/woodshed/releases/download/v0.2.0/other.zip")],
        );
        let u = from_json(&body, "0.1.0", Some("Woodshed-macos.dmg")).unwrap().unwrap();
        assert_eq!(u.version, "0.2.0");
        assert_eq!(u.download.as_deref(), Some(DMG));
        assert!(u.page.ends_with("/tag/v0.2.0"));
    }

    #[test]
    fn same_older_and_pre_releases_are_not_offered() {
        assert_eq!(from_json(&release("v0.1.0", false, &[]), "0.1.0", None).unwrap(), None);
        assert_eq!(from_json(&release("v0.0.9", false, &[]), "0.1.0", None).unwrap(), None);
        assert_eq!(from_json(&release("v0.2.0", true, &[]), "0.1.0", None).unwrap(), None);
    }

    #[test]
    fn links_from_elsewhere_are_never_opened() {
        let body = serde_json::json!({
            "tag_name": "v0.2.0", "html_url": "https://evil.example/woodshed",
            "assets": [{"name": "Woodshed-macos.dmg", "browser_download_url": "https://evil.example/Woodshed-macos.dmg"}],
        })
        .to_string();
        let u = from_json(&body, "0.1.0", Some("Woodshed-macos.dmg")).unwrap().unwrap();
        assert_eq!(u.page, LATEST_PAGE);
        assert_eq!(u.download, None);
        assert!(from_json("not json", "0.1.0", None).is_err());
    }
}
