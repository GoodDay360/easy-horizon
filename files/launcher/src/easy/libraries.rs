//! easy-horizon: open-source libraries a Minecraft folder lacks (such as LWJGL's), downloaded into
//! the import. A child module of `sources` (its `#[path]`), for its private parts.
use super::{fetch_checked, write_file, Fetch, Found};
use std::path::Path;

/// Mojang's libraries that are open source, by their path under `libraries`: Brigadier and
/// DataFixerUpper (MIT, github.com/Mojang), and jtracy's natives jars, which hold only the Tracy
/// profiler's library (3-clause BSD, its `Tracy_LICENSE`). Every other `com/mojang/` file (the
/// game's own, authlib, jtracy's classes) still comes from the player's install.
fn open_mojang_library(relative: &Path) -> bool {
    let file = relative
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    relative.starts_with("com/mojang/brigadier")
        || relative.starts_with("com/mojang/datafixerupper")
        || (relative.starts_with("com/mojang/jtracy") && file.contains("-natives-"))
}

/// Whether the library at `relative` may be downloaded: anything outside `com/mojang/`, and
/// Mojang's open-source ones.
fn open_library(relative: &Path) -> bool {
    !relative.starts_with("com/mojang") || open_mojang_library(relative)
}

/// Downloads every open-source library `found` lacks into the import (`imported`), from the URL
/// its version file gives, checked by its sha1. One that can't be downloaded (closed, no URL, a
/// failed or tampered download) is skipped and the rest are still downloaded: the import then
/// names what is still missing.
pub(super) fn download_open_libraries(
    found: &Found,
    imported: &Path,
    fetch: Fetch,
    log: &dyn Fn(String),
) {
    let Some(manifest) = found.manifest.as_ref() else {
        return;
    };
    let missing = horizon_platform::prepare::artifacts::missing_library_downloads(
        &found.base.join("libraries"),
        manifest,
        Some(imported),
    );
    for library in missing {
        let file = library.relative.display().to_string();
        if !open_library(&library.relative) {
            log(format!(
                "{file} is missing and is not open source: it must come from your launcher"
            ));
            continue;
        }
        let Some(url) = library.url.filter(|u| u.starts_with("https://")) else {
            log(format!(
                "{file} is missing and its version file gives no download"
            ));
            continue;
        };
        log(format!("Downloading the missing library {file} from {url}"));
        let destination = imported.join("libraries/client").join(&library.relative);
        if let Err(e) = fetch_checked(fetch, &url, &library.sha1)
            .and_then(|body| write_file(&destination, &body))
        {
            log(format!("Couldn't download {file}: {e}"));
        }
    }
}
