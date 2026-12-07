//! easy-horizon: what this fork adds to upstream Horizon's launcher, kept apart from upstream's
//! files so that upstream's changes rarely meet ours. Upstream's files only call in here, each call
//! marked `easy-horizon:` (patches/, one patch per upstream file).
//!
//! - [`offline`]: offline names, which play with no Microsoft account.
//! - [`mirror_builds`]: upstream's mirror builds, on the Nightly channel.
//! - [`text`]: the words that differ from upstream's (the app's name, the offline-only labels).
//! - [`launcher_asset_name`]: this launcher's release files, `easy-horizon-*`.
//! - [`own_launcher_releases`]: this launcher updates from this repository's releases.
pub mod mirror_builds;
pub mod offline;

/// The app's name.
pub const APP_NAME: &str = "Easy Horizon";
/// What it is, in a line (app menus).
pub fn description() -> String {
    format!(
        "Play Horizon, Minecraft: Java Edition {} rewritten in Rust, with an offline name",
        horizon_platform::version::VANILLA_VERSION
    )
}
/// Words an app menu's search finds it by.
pub const KEYWORDS: &str = "minecraft;horizon;offline;launcher;game;java;";
/// Who publishes it, and where to read about it.
pub const PUBLISHER: &str = "Easy Horizon (unofficial Horizon fork)";
pub const ABOUT_URL: &str = "https://github.com/GoodDay360/easy-horizon";

/// What the launcher says instead of upstream's `en`, before it is translated. A name and the
/// offline-only labels; anything else is upstream's.
pub fn text(en: &str) -> &str {
    match en {
        "Horizon Launcher" => APP_NAME,
        "Quit Horizon Launcher" => "Quit Easy Horizon",
        "Sign in with Microsoft" | "Sign in to play" => "Add an offline name",
        _ => en,
    }
}

/// This launcher's release file for upstream's file name `upstream`
/// (`horizon-launcher-linux-x86_64.tar.gz` -> `easy-horizon-linux-x86_64.tar.gz`); any other name
/// as it is.
pub fn launcher_asset_name(upstream: &'static str) -> &'static str {
    match upstream {
        "horizon-launcher-linux-x86_64.tar.gz" => "easy-horizon-linux-x86_64.tar.gz",
        "horizon-launcher-linux-x86_64.AppImage" => "easy-horizon-linux-x86_64.AppImage",
        "horizon-launcher-macos-arm64.zip" => "easy-horizon-macos-arm64.zip",
        "horizon-launcher-macos-x64.zip" => "easy-horizon-macos-x64.zip",
        "horizon-launcher-windows-x64.zip" => "easy-horizon-windows-x64.zip",
        "horizon-launcher-windows-arm64.zip" => "easy-horizon-windows-arm64.zip",
        other => other,
    }
}

/// Whether a file name (without extension) is this launcher's setup: `easy-horizon-setup`, or
/// upstream's `horizon-launcher-setup`.
pub fn is_setup_name(stem: &str) -> bool {
    let stem = stem.to_ascii_lowercase();
    stem.starts_with("easy-horizon-setup") || stem.starts_with("horizon-launcher-setup")
}

/// The release list launcher updates come from: this repository's GitHub releases (never
/// upstream's launcher, which would replace this one), in GitHub's format.
pub fn own_launcher_releases() -> serde_json::Value {
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=30",
        horizon_addresses::EASY_REPO
    );
    crate::github::json_optional(&url)
        .ok()
        .flatten()
        .unwrap_or_else(|| serde_json::json!([]))
}

/// The list game builds come from: upstream's live list on its own server (its GitHub organization
/// is gone), or `HORIZON_RELEASE_LIST` (an `https://` address).
pub fn release_list_url() -> String {
    std::env::var("HORIZON_RELEASE_LIST")
        .ok()
        .filter(|u| u.starts_with("https://"))
        .unwrap_or_else(|| format!("{}/releases.json", horizon_addresses::UPSTREAM_DOWNLOADS))
}

/// Where release `tag`'s file `name` is downloaded from (`tag_part` and `name_part` being them as
/// address parts): a mirror build's where upstream's mirror catalog says, this launcher's own
/// releases from this repository, every other build from upstream's own downloads (its GitHub
/// organization is gone).
pub fn asset_url(tag: &str, name: &str, tag_part: &str, name_part: &str) -> String {
    if mirror_builds::is_mirror_tag(tag) {
        if let Some(file) = mirror_builds::file(tag, name) {
            return file.url;
        }
    }
    let base = if crate::backend::launcher_version(tag).is_some() {
        format!(
            "https://github.com/{}/releases/download",
            horizon_addresses::EASY_REPO
        )
    } else {
        horizon_addresses::UPSTREAM_DOWNLOADS.to_owned()
    };
    format!("{base}/{tag_part}/{name_part}")
}

/// Whose keys sign release `tag`: this repository's for its launcher releases, upstream's for game
/// builds.
pub fn signing_repo(tag: &str, upstream: &'static str) -> &'static str {
    if crate::backend::launcher_version(tag).is_some() {
        horizon_addresses::EASY_REPO
    } else {
        upstream
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_and_its_files_have_their_own_names() {
        assert_eq!(text("Horizon Launcher"), "Easy Horizon");
        assert_eq!(text("Sign in to play"), "Add an offline name");
        assert_eq!(text("Play"), "Play");
        assert_eq!(
            launcher_asset_name("horizon-launcher-windows-x64.zip"),
            "easy-horizon-windows-x64.zip"
        );
        assert_eq!(launcher_asset_name("horizon-linux-x86_64.tar.gz"), "horizon-linux-x86_64.tar.gz");
        assert!(is_setup_name("Easy-Horizon-Setup (1)"));
        assert!(is_setup_name("horizon-launcher-setup"));
        assert!(!is_setup_name("horizon-launcher"));
    }
}
