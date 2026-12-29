//! easy-horizon: missing libraries (LWJGL natives and the other game libraries, on every OS
//! and architecture) downloaded into the import. A child module of `sources` (its `#[path]`).
use super::{fetch_checked, sha1_hex, write_file, Fetch, Found, Pins};
use std::fs;
use std::path::Path;

/// Downloads every library `found`'s pinned version file lists that the folder and the import
/// (`imported`) lack or have with another sha1, from the URL that file gives, checked by its
/// sha1. A failed download is a line in the log; the rest are still downloaded.
pub(super) fn download_missing_libraries(
    found: &Found,
    pins: &Pins,
    imported: &Path,
    fetch: Fetch,
    log: &dyn Fn(String),
) {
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
        if !library.url.starts_with("https://") {
            continue;
        }
        let file = relative.display().to_string();
        log(format!(
            "Downloading the missing library {file} from {}",
            library.url
        ));
        if let Err(e) = fetch_checked(fetch, &library.url, &library.sha1)
            .and_then(|body| write_file(&library.destination, &body))
        {
            log(format!("Couldn't download {file}: {e}"));
        }
    }
}
