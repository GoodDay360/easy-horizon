//! easy-horizon: open-source libraries a Minecraft folder in the official layout lacks (the
//! Modrinth App's 26.3 lacked lwjgl-freetype), downloaded into the import so the folder is used.
//! Upstream downloads them only for a folder it links (`download_libraries`, Prism's layout) and
//! passes an official-layout folder over. A child module of `sources` (its `#[path]`).
use super::{fetch_checked, sha1_hex, write_file, Fetch, Found, Pins};
use std::fs;
use std::path::Path;

/// Downloads every library `found`'s pinned version file lists that the folder and the import
/// (`imported`) lack, from the URL that file gives, checked by its sha1: only open-source ones,
/// never one under `com/mojang/` (the game's own files still come from the player's install).
/// A failed download is a line in the log; the folder is then passed over as upstream does.
pub(super) fn download_open_libraries(
    found: &Found,
    pins: &Pins,
    imported: &Path,
    fetch: Fetch,
    log: &dyn Fn(String),
) {
    if !found.official_layout(&pins.version) {
        return;
    }
    let Some(manifest) = found.manifest.as_ref().and_then(|m| fs::read(m).ok()) else {
        return;
    };
    // The URLs and checksums only from the pinned file's bytes, read once.
    if !pins.manifests.contains(&sha1_hex(&manifest)) {
        return;
    }
    let client = imported.join("libraries/client");
    for library in horizon_platform::prepare::artifacts::libraries_to_download(
        &found.base.join("libraries"),
        &manifest,
        imported,
    ) {
        let Ok(relative) = library.destination.strip_prefix(&client) else {
            continue;
        };
        if relative.starts_with("com/mojang") || !library.url.starts_with("https://") {
            continue;
        }
        let file = relative.display().to_string();
        log(format!("Downloading the missing library {file} from {}", library.url));
        if let Err(e) = fetch_checked(fetch, &library.url, &library.sha1)
            .and_then(|body| write_file(&library.destination, &body))
        {
            log(format!("Couldn't download {file}: {e}"));
        }
    }
}
