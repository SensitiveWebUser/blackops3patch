// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const UPDATE_REPO: &str = match option_env!("BLACKOPS3PATCH_UPDATE_REPO") {
    Some(repo) => repo,
    None => "",
};

pub fn is_valid_repo(repo: &str) -> bool {
    let segment = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    match repo.split_once('/') {
        Some((owner, name)) => segment(owner) && segment(name),
        None => false,
    }
}

pub fn is_valid_tag(tag: &str) -> bool {
    (1..=64).contains(&tag.len())
        && !tag.starts_with('.')
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

/// Never the response's `html_url`: a tampered body can pick only the tag, not the destination.
pub fn release_page(repo: &str, tag: &str) -> Result<String, crate::ErrorCode> {
    if !is_valid_repo(repo) {
        return Err(crate::ErrorCode::ReleaseNotConfigured);
    }
    if !is_valid_tag(tag) {
        return Err(crate::ErrorCode::BadTag);
    }
    Ok(format!("https://github.com/{repo}/releases/tag/{tag}"))
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AppInfo {
    pub version: &'static str,
    pub commit: &'static str,
    pub update_repo: Option<&'static str>,
    pub license: &'static str,
    pub source_url: &'static str,
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub playername_max: usize,
    #[cfg_attr(feature = "specta", specta(type = u32))]
    pub password_max: usize,
    pub default_playername: String,
    pub patch_dll: &'static str,
    pub proxy_dll: &'static str,
    pub data_dir: &'static str,
    pub trace_log: &'static str,
    pub crash_log: &'static str,
    pub installer_log: &'static str,
    pub os: &'static str,
    pub proxy_backup: &'static str,
    pub elevated: bool,
}

pub fn app_info() -> AppInfo {
    use contracts::{conf, files, version};
    AppInfo {
        version: version::VERSION,
        commit: version::COMMIT,
        update_repo: is_valid_repo(UPDATE_REPO).then_some(UPDATE_REPO),
        license: env!("CARGO_PKG_LICENSE"),
        source_url: env!("CARGO_PKG_REPOSITORY"),
        playername_max: conf::PLAYERNAME_MAX,
        password_max: conf::PASSWORD_MAX,
        default_playername: String::from_utf8_lossy(conf::DEFAULT_PLAYERNAME).into_owned(),
        patch_dll: files::PATCH_DLL,
        proxy_dll: files::PROXY_DLL,
        data_dir: files::DATA_DIR,
        trace_log: files::TRACE_LOG,
        crash_log: files::CRASH_LOG,
        installer_log: crate::diagnostics::INSTALLER_ERROR_LOG,
        os: std::env::consts::OS,
        proxy_backup: files::PROXY_BACKUP,
        elevated: crate::running_elevated(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::{conf, version};

    #[test]
    fn the_default_build_has_no_update_feed() {
        if option_env!("BLACKOPS3PATCH_UPDATE_REPO").is_none() {
            assert_eq!(app_info().update_repo, None);
        }
    }

    #[test]
    fn a_configured_update_feed_is_this_project_s_repository() {
        if let Some(repo) = option_env!("BLACKOPS3PATCH_UPDATE_REPO") {
            assert_eq!(
                format!("https://github.com/{repo}"),
                env!("CARGO_PKG_REPOSITORY")
            );
        }
    }

    #[test]
    fn the_version_is_the_crate_s_and_the_default_name_survives_decoding() {
        let i = app_info();
        assert_eq!(i.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(i.commit, version::COMMIT);
        assert_eq!(i.default_playername.as_bytes(), conf::DEFAULT_PLAYERNAME);
    }

    #[test]
    fn about_names_the_licence_and_the_source() {
        let i = app_info();
        assert_eq!(i.license, "AGPL-3.0-or-later");
        assert!(i.source_url.starts_with("https://"), "{}", i.source_url);
    }

    #[test]
    fn repo_validation() {
        assert!(
            UPDATE_REPO.is_empty() || is_valid_repo(UPDATE_REPO),
            "the configured repo must be valid"
        );
        for ok in ["a/b", "my-org/my.repo_name"] {
            assert!(is_valid_repo(ok), "{ok}");
        }
        for bad in [
            "",
            "/",
            "a/",
            "/b",
            "a/b/c",
            "a b/c",
            "a/b?x=1",
            "a/b#f",
            "../x",
            "a/..",
            "a/.",
            "https://x/y",
            "a\\b",
            "a/b\n",
        ] {
            assert!(!is_valid_repo(bad), "{bad:?}");
        }
    }

    #[test]
    fn release_page_is_built_from_the_repo_and_a_checked_tag() {
        assert_eq!(
            release_page("o/n", "v1.2.0").as_deref(),
            Ok("https://github.com/o/n/releases/tag/v1.2.0")
        );
        for bad in [
            "",
            "../x",
            "v1?x=1",
            "v1/2",
            ".v1",
            "v1#a",
            "v1 2",
            "v1\n",
            "v1%2F",
            &"9".repeat(65),
        ] {
            assert_eq!(
                release_page("o/n", bad),
                Err(crate::ErrorCode::BadTag),
                "{bad:?}"
            );
        }
        for repo in ["", "not a repo"] {
            assert_eq!(
                release_page(repo, "v1"),
                Err(crate::ErrorCode::ReleaseNotConfigured),
                "{repo:?}"
            );
        }
        assert!(is_valid_tag(&"9".repeat(64)));
        assert!(is_valid_tag("3.05.0-beta+1_a"));
    }

    #[test]
    fn the_ui_and_tauri_manifests_leave_the_version_to_cargo() {
        let ui = include_str!("../../ui/package.json");
        assert!(!ui.contains("\"version\""), "package.json");
        let tauri = include_str!("../../src-tauri/tauri.conf.json");
        assert!(!tauri.contains("\"version\""), "tauri.conf.json");
        assert!(!version::VERSION.is_empty());
    }
}
