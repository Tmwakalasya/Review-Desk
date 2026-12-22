use std::path::Path;

/// Tauri installs external binaries beside the desktop executable on Windows
/// and in /usr/bin alongside the desktop executable in Debian packages.
pub fn resolve(command: &str, desktop: &Path) -> Result<String, String> {
    if command != "review-desk" {
        return Ok(command.to_owned());
    }
    let name = if cfg!(windows) {
        "review-desk.exe"
    } else {
        "review-desk"
    };
    let bundled = desktop
        .parent()
        .ok_or("Desktop executable has no directory")?
        .join(name);
    if !bundled.is_file() {
        return Err("Bundled Review Desk CLI is missing. Reinstall the desktop package or select an external CLI path.".into());
    }
    bundled
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| "CLI path is not UTF-8".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_external_command() {
        assert_eq!(
            resolve("/custom path/review-desk", Path::new("/missing/desktop")).unwrap(),
            "/custom path/review-desk"
        );
    }
    #[test]
    fn missing_bundle_fails_instead_of_using_path() {
        assert!(resolve("review-desk", Path::new("/nonexistent-review-desk/desktop")).is_err());
    }
    #[test]
    fn resolves_sibling_with_spaces() {
        let dir = std::env::temp_dir().join(format!("review desk cli {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = if cfg!(windows) {
            "review-desk.exe"
        } else {
            "review-desk"
        };
        let cli = dir.join(name);
        std::fs::write(&cli, b"fixture").unwrap();
        assert_eq!(
            resolve("review-desk", &dir.join("desktop")).unwrap(),
            cli.to_str().unwrap()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
