//! Prepare a private per-browser bundle without modifying existing installations.
use std::{fs, path::Path, process::Command};
use tauri::Manager;

#[cfg(test)]
const PAGE: &str = "chrome-extension://bhnocdjfplimekdiaagkejfebdffcccj/index.html";
macro_rules! asset {
    ($name:literal) => {
        (
            $name,
            include_bytes!(concat!("../../../chrome-tab-library/", $name)).as_slice(),
        )
    };
}
const FILES: &[(&str, &[u8])] = &[
    asset!("manifest.json"),
    asset!("index.html"),
    asset!("library.mjs"),
    asset!("popup.mjs"),
    asset!("sessions.mjs"),
    asset!("hub-worker.mjs"),
    asset!("hub.mjs"),
    asset!("bridge.mjs"),
    asset!("history.mjs"),
    asset!("style.css"),
];

// Only write into a freshly created directory. Never overwrite an existing installation.
pub fn prepare(dir: &Path, cfg: &serde_json::Value) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let mut files = FILES.to_vec();
    let pairing = cfg.to_string();
    files.push(("pairing.json", pairing.as_bytes()));
    let mut m: serde_json::Value = serde_json::from_slice(FILES[0].1).map_err(|_| "manifest")?;
    if matches!(cfg["browser"].as_str(), Some("Firefox" | "Zen" | "Safari")) {
        m.as_object_mut().unwrap().remove("key");
        m["background"] = serde_json::json!({"scripts":["hub-worker.mjs"],"type":"module"});
        m["permissions"]
            .as_array_mut()
            .unwrap()
            .retain(|v| v != "tabGroups" && v != "favicon");
        if cfg["browser"] == "Safari" {
            // Safari's converter ignores background.type and incognito.
            m.as_object_mut().unwrap().remove("incognito");
            m["background"] = serde_json::json!({"page":"background.html"});
            m["icons"] = serde_json::json!({"128":"icon.png"});
            files.push(("icon.png", include_bytes!("../icons/128x128.png")));
            files.push((
                "background.html",
                br#"<!doctype html><script type="module" src="hub-worker.mjs"></script>"#,
            ));
        } else {
            m["browser_specific_settings"] = serde_json::json!({"gecko":{"id":"tab-library@hengentos.local","data_collection_permissions":{"required":["none"]}}});
        }
    }
    let manifest = m.to_string();
    files[0].1 = manifest.as_bytes();
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {
            use std::io::Write;
            for (name, bytes) in &files {
                fs::File::create_new(dir.join(name))
                    .and_then(|mut f| f.write_all(bytes))
                    .map_err(|_| "write")?;
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err("write".into()),
    }
    if dir.is_symlink()
        || dir.metadata().map_err(|_| "folder")?.permissions().mode() & 0o077 != 0
        || fs::read_dir(dir).map_err(|_| "folder")?.any(|item| {
            item.map_or(true, |item| {
                let name = item.file_name();
                name != ".DS_Store" && !files.iter().any(|(file, _)| name == *file)
            })
        })
    {
        return Err("modified".into());
    }
    for (name, bytes) in &files {
        let path = dir.join(name);
        let meta = fs::symlink_metadata(&path).map_err(|_| "modified")?;
        if !meta.is_file()
            || meta.len() != bytes.len() as u64
            || fs::read(path).map_err(|_| "modified")? != *bytes
        {
            return Err("modified".into());
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn chrome_library(window: tauri::WebviewWindow, browser: String) -> Result<(), String> {
    if window.label() != "main" || !window.is_visible().unwrap_or(false) {
        return Err("not_visible".into());
    }
    let base = window.path().app_data_dir().map_err(|_| "folder")?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut open = Command::new("/usr/bin/open");
        fs::create_dir_all(&base).map_err(|_| "folder")?;
        let cfg = crate::browser_hub::pairing(&base, &browser)?;
        let dir = base.join(format!("HengentOS {browser} 1.5.0"));
        prepare(&dir, &cfg)?;
        crate::browser_hub::register(&cfg)?;
        open.arg("-R").arg(dir);
        if open.status().is_ok_and(|s| s.success()) {
            Ok(())
        } else {
            Err("open".to_string())
        }
    })
    .await
    .map_err(|_| "launch")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use sha2::{Digest, Sha256};

    #[test]
    fn extension_identity_matches_launcher() {
        let manifest: serde_json::Value = serde_json::from_slice(FILES[0].1).unwrap();
        let key = base64::engine::general_purpose::STANDARD
            .decode(manifest["key"].as_str().unwrap())
            .unwrap();
        let id: String = Sha256::digest(key)[..16]
            .iter()
            .flat_map(|b| [b >> 4, b & 15])
            .map(|n| char::from(b'a' + n))
            .collect();
        assert_eq!(PAGE, format!("chrome-extension://{id}/index.html"));
    }

    #[test]
    fn setup_is_repeatable_and_preserves_edits() {
        let root = std::env::temp_dir().join(format!(
            "chrome-library-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        prepare(&root, &serde_json::json!({"browser":"Chrome"})).unwrap();
        fs::write(root.join(".DS_Store"), "").unwrap();
        prepare(&root, &serde_json::json!({"browser":"Chrome"})).unwrap();
        let page = root.join("index.html");
        fs::write(&page, "user edit").unwrap();
        assert_eq!(
            prepare(&root, &serde_json::json!({"browser":"Chrome"})).unwrap_err(),
            "modified"
        );
        assert_eq!(fs::read_to_string(page).unwrap(), "user edit");
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
#[test]
fn paired_browser_bundles() {
    let root = std::env::temp_dir().join(format!("hub-bundles-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut keys = std::collections::HashSet::new();
    for browser in crate::browser_hub::BROWSERS {
        let cfg = crate::browser_hub::pairing(&root, browser).unwrap();
        assert!(keys.insert(cfg["key"].clone()));
        let dir = root.join(browser);
        prepare(&dir, &cfg).unwrap();
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("manifest.json")).unwrap()).unwrap();
        if browser == "Safari" {
            assert_eq!(manifest["background"]["page"], "background.html");
        } else {
            assert_eq!(manifest["incognito"], "not_allowed");
        }
        assert_eq!(
            manifest["host_permissions"],
            serde_json::json!(["http://127.0.0.1/*"])
        );
        let chromium = matches!(browser, "Chrome" | "Edge" | "Brave");
        assert_eq!(
            manifest["background"]["service_worker"].is_string(),
            chromium
        );
        assert_eq!(manifest["key"].is_string(), chromium);
        assert_eq!(
            manifest["browser_specific_settings"]["gecko"]["id"].is_string(),
            matches!(browser, "Firefox" | "Zen")
        );
        if browser == "Safari" && std::env::var_os("HUB_SAFARI_PACKAGE").is_some() {
            let status = Command::new("xcrun")
                .args([
                    "safari-web-extension-converter",
                    "--no-open",
                    "--no-prompt",
                    "--macos-only",
                    "--app-name",
                    "HubTest",
                    "--bundle-identifier",
                    "local.hengentos.HubTest",
                    "--project-location",
                ])
                .arg(root.join("project"))
                .arg(dir)
                .status()
                .unwrap();
            assert!(status.success());
            let build = Command::new("xcodebuild")
                .arg("-project")
                .arg(root.join("project/HubTest/HubTest.xcodeproj"))
                .args(["-scheme", "HubTest", "-derivedDataPath"])
                .arg(root.join("derived"))
                .args([
                    "-quiet",
                    "-disableAutomaticPackageResolution",
                    "CODE_SIGNING_ALLOWED=NO",
                    "build",
                ])
                .status()
                .unwrap();
            assert!(build.success());
        }
        println!("PASS {browser} manifest and private pairing");
    }
    assert!(crate::browser_hub::pairing(&root, "../bad").is_err());
    fs::remove_dir_all(root).unwrap();
}
