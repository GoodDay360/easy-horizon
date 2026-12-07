//! easy-horizon: open-source libraries a Minecraft folder lacks (such as LWJGL's), downloaded into
//! the import. A child module of `sources` (its `#[path]`), for its private parts.
use super::{fetch_checked, write_file, Fetch, Found};
use std::path::Path;

/// Downloads the first library `found` lacks into the import (`imported`), from the
/// URL its version file gives, checked by its sha1: only an open-source one, never one under
/// `com/mojang/` (the game's own files still come from the player's install). Whether it did.
pub(super) fn download_open_library(found: &Found, imported: &Path, fetch: Fetch, log: &dyn Fn(String)) -> bool {
    let Some(manifest) = found.manifest.as_ref() else {
        return false;
    };
    let Some(library) = horizon_platform::prepare::artifacts::missing_library_download(
        &found.base.join("libraries"),
        manifest,
        Some(imported),
    ) else {
        return false;
    };
    if library.relative.starts_with("com/mojang") {
        return false;
    }
    let Some(url) = library.url.filter(|u| u.starts_with("https://")) else {
        return false;
    };
    let file = library.relative.display().to_string();
    log(format!("Downloading the missing library {file} from {url}"));
    let destination = imported.join("libraries/client").join(&library.relative);
    match fetch_checked(fetch, &url, &library.sha1).and_then(|body| write_file(&destination, &body)) {
        Ok(()) => true,
        Err(e) => {
            log(format!("Couldn't download {file}: {e}"));
            false
        }
    }
}
