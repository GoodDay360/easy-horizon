//! Upstream's mirror builds, offered on the Nightly channel only.
//!
//! While GitHub hides Horizon, upstream builds Nightlies off GitHub and serves them from its
//! download server, listed in `catalog.json` there rather than in `releases.json`. The catalog is
//! signed by upstream's mirror key ([`KEYS`]) over [`DOMAIN`] and its bytes, and gives every file's
//! path, size and SHA-256. So a mirror build is trusted through the catalog: the catalog must verify
//! before anything in it is listed, and each download is checked against the SHA-256 it gives.
//!
//! Mirror builds join the release list as ordinary Nightlies (listed under the version their title
//! names, `nightly-2026-12-06-11cd443`, and kept under their mirror tag,
//! `nightly-2026-12-06-11cd443-mirror.2`, for their downloads). The Stable channel never picks one
//! ([`crate::nightly::stable_builds`]): it follows upstream's main list alone.
use horizon_release_sign::PublicKey;
use std::io::Read;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Upstream's mirror keys.
const KEYS: &str = include_str!("mirror-keys.txt");
/// What a catalog signature is over, before the file's bytes.
const DOMAIN: &str = "horizon mirror catalog v1\n";
/// The catalog format read; another one is ignored whole.
const FORMAT: u64 = 1;
/// Larger than any catalog or signature file: one is read no further.
const MAX_CATALOG: u64 = 16 << 20;
const MAX_SIGNATURE: u64 = 64 << 10;
/// How long a catalog read (or a failure to read one) stands before it is read again.
const FRESH: Duration = Duration::from_secs(10 * 60);
const RETRY: Duration = Duration::from_secs(60);

/// One file of a mirror release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

/// One release of the catalog: a game build (with a title) or an SDK (`sdk-<commit>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    pub tag: String,
    /// "Nightly 2026-12-06 · 11cd443", without upstream's "(mirror build 2)"; empty for an SDK.
    pub title: String,
    pub published: String,
    pub notes: String,
    pub files: Vec<File>,
}

/// Whether `tag` is a mirror build's (`nightly-2026-12-06-11cd443-mirror.2`).
pub fn is_mirror_tag(tag: &str) -> bool {
    tag.rsplit_once("-mirror.")
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The version a Nightly mirror build is the same game build as: `nightly-2026-12-06-11cd443` for
/// its mirror tag `nightly-2026-12-06-11cd443-mirror.2` (an instance can keep that old name, which
/// upstream's mirror launchers installed it as); any other version as it is. Upstream publishes the
/// build, and its signed mod SDK index, under that plain version.
pub fn plain_version(version: &str) -> &str {
    match version.rsplit_once("-mirror.") {
        Some((plain, _)) if version.starts_with("nightly-") && is_mirror_tag(version) => plain,
        _ => version,
    }
}

/// Whether the signed catalog gives `sha256` for the file `name` of release `tag`: an SDK's
/// (`sdk-<commit>`), or a mirror build's by its tag or by its [`plain_version`]. Upstream signs these
/// with keys this launcher's base doesn't know yet; the catalog is how it vouches for them here.
pub fn vouches(tag: &str, name: &str, sha256: &str) -> bool {
    vouches_in(&builds(), tag, name, sha256)
}

fn vouches_in(builds: &[Build], tag: &str, name: &str, sha256: &str) -> bool {
    builds
        .iter()
        .filter(|b| b.tag == tag || (is_mirror_tag(&b.tag) && plain_version(&b.tag) == tag))
        .flat_map(|b| &b.files)
        .any(|f| f.name == name && f.sha256.eq_ignore_ascii_case(sha256))
}

/// Whether one of the mirror keys signed the catalog `bytes`.
pub fn signed(bytes: &[u8], signature: &str) -> bool {
    signed_by(bytes, signature, &keys())
}

fn signed_by(bytes: &[u8], signature: &str, keys: &[PublicKey]) -> bool {
    let mut message = DOMAIN.as_bytes().to_vec();
    message.extend_from_slice(bytes);
    !keys.is_empty() && horizon_release_sign::signs(&message, signature, keys)
}

fn keys() -> Vec<PublicKey> {
    horizon_release_sign::parse_keys(KEYS).unwrap_or_default()
}

/// The releases of a verified catalog, its files read from `base`; why not when it can't be used.
pub fn parse(bytes: &[u8], base: &str) -> Result<Vec<Build>, String> {
    let catalog: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("mirror catalog: {e}"))?;
    if catalog["format"].as_u64() != Some(FORMAT) {
        return Err(format!(
            "mirror catalog: format {} is not {FORMAT}",
            catalog["format"]
        ));
    }
    let plain = |text: &str| {
        !text.is_empty()
            && text.len() <= 200
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@' | b'+'))
            && !text.starts_with('.')
    };
    let relative = |path: &str| {
        !path.is_empty()
            && !path.starts_with('/')
            && path.split('/').all(|part| plain(part) && part != "..")
    };
    let hex = |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
    let mut out = Vec::new();
    for r in catalog["releases"].as_array().into_iter().flatten() {
        let tag = r["tag"].as_str().unwrap_or_default();
        if !plain(tag) {
            continue;
        }
        let mut files = Vec::new();
        for f in r["files"].as_array().into_iter().flatten() {
            let (Some(name), Some(path), Some(size), Some(sha256)) = (
                f["name"].as_str(),
                f["path"].as_str(),
                f["size"].as_u64(),
                f["sha256"].as_str(),
            ) else {
                continue;
            };
            if plain(name) && relative(path) && hex(sha256) {
                files.push(File {
                    name: name.into(),
                    // The launcher reads a download's file name (and so its kind) from the end of
                    // its address: the object's address then ends with it, as a query the server
                    // doesn't read.
                    url: format!("{base}/{path}?file=/{name}"),
                    size,
                    sha256: sha256.to_ascii_lowercase(),
                });
            }
        }
        let build = &r["build"];
        let title = build["title"].as_str().unwrap_or_default();
        // "Nightly 2026-12-06 · 11cd443 (mirror build 2)": the version is in the part before.
        let title = title.split(" (").next().unwrap_or_default().trim().to_owned();
        out.push(Build {
            tag: tag.into(),
            title,
            published: build["published_at"].as_str().unwrap_or_default().into(),
            notes: build["notes"].as_str().unwrap_or_default().into(),
            files,
        });
    }
    Ok(out)
}

type Cached = Option<(Instant, Arc<Vec<Build>>)>;
static CACHE: Mutex<Cached> = Mutex::new(None);

/// The catalog's releases now (read again every ten minutes); none while it can't be read or
/// doesn't verify, so the mirror then adds nothing.
pub fn builds() -> Arc<Vec<Build>> {
    let mut cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, builds)) = cache.as_ref() {
        let fresh = if builds.is_empty() { RETRY } else { FRESH };
        if at.elapsed() < fresh {
            return builds.clone();
        }
    }
    let builds = match read() {
        Ok(builds) => Arc::new(builds),
        Err(why) => {
            eprintln!("Horizon: the mirror's builds are not listed: {why}");
            // A failure keeps the last catalog read, if any.
            cache
                .as_ref()
                .map(|(_, b)| b.clone())
                .unwrap_or_default()
        }
    };
    *cache = Some((Instant::now(), builds.clone()));
    builds
}

fn read() -> Result<Vec<Build>, String> {
    if std::env::var_os("HORIZON_NO_MIRROR").is_some() {
        return Ok(Vec::new());
    }
    let base = horizon_addresses::UPSTREAM_DOWNLOADS;
    let fetch = |name: &str, cap: u64| -> Result<Vec<u8>, String> {
        let response = crate::backend::get_unless_missing(&format!("{base}/{name}"))?
            .ok_or_else(|| format!("{base}/{name} answered 404"))?;
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(cap)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{base}/{name}: {e}"))?;
        Ok(bytes)
    };
    let bytes = fetch("catalog.json", MAX_CATALOG)?;
    let signature = fetch("catalog.json.sig", MAX_SIGNATURE)?;
    if !signed(&bytes, &String::from_utf8_lossy(&signature)) {
        return Err("the mirror catalog isn't signed by upstream's mirror key".into());
    }
    parse(&bytes, base)
}

/// The file `name` of the mirror release `tag`, when the catalog lists it.
pub fn file(tag: &str, name: &str) -> Option<File> {
    file_in(&builds(), tag, name)
}

/// The SHA-256 the catalog gives for the file `name` of mirror release `tag`, or why it can't be
/// checked (then it isn't installed).
pub fn sha256(tag: &str, name: &str) -> Result<String, String> {
    file(tag, name).map(|f| f.sha256).ok_or_else(|| {
        crate::i18n::trf(
            "{tag} is no longer in Horizon's mirror catalog, so it can't be checked: it was not \
             installed.",
            &[("tag", tag)],
        )
    })
}

fn file_in(builds: &[Build], tag: &str, name: &str) -> Option<File> {
    builds
        .iter()
        .find(|b| b.tag == tag)?
        .files
        .iter()
        .find(|f| f.name == name)
        .cloned()
}

/// `list` (upstream's `releases.json`) with the mirror's game builds added, in GitHub's format,
/// except one whose version the list already has.
pub fn with_mirror(list: serde_json::Value) -> serde_json::Value {
    with_builds(list, &builds())
}

fn with_builds(list: serde_json::Value, builds: &[Build]) -> serde_json::Value {
    let mut all = match list {
        serde_json::Value::Array(all) => all,
        _ => Vec::new(),
    };
    let listed: Vec<String> = all
        .iter()
        .filter_map(|r| r["name"].as_str().map(str::to_owned))
        .collect();
    for b in builds {
        if !b.tag.starts_with("nightly-")
            || !is_mirror_tag(&b.tag)
            || !b.title.starts_with("Nightly ")
            || listed.iter().any(|name| name.starts_with(&b.title))
        {
            continue;
        }
        let assets: Vec<serde_json::Value> = b
            .files
            .iter()
            .filter(|f| f.name != horizon_release_sign::SUMS)
            .map(|f| {
                serde_json::json!({
                    "name": f.name,
                    "size": f.size,
                    "browser_download_url": f.url,
                })
            })
            .collect();
        all.push(serde_json::json!({
            "tag_name": b.tag,
            "name": b.title,
            "body": b.notes,
            "published_at": b.published,
            "draft": false,
            "prerelease": true,
            "assets": assets,
        }));
    }
    serde_json::Value::Array(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOG: &str = r#"{"format": 1, "seq": 2, "bases": ["https://dl.example"], "releases": [
        {"tag": "nightly-2026-12-06-11cd443-mirror.2",
         "build": {"title": "Nightly 2026-12-06 · 11cd443 (mirror build 2)",
                   "published_at": "2026-12-06T19:57:00Z", "notes": "n"},
         "files": [
            {"name": "SHA256SUMS", "path": "objects/aa", "size": 1, "sha256": "1111111111111111111111111111111111111111111111111111111111111111"},
            {"name": "horizon-linux-x86_64.tar.gz", "path": "objects/bb", "size": 7, "sha256": "2222222222222222222222222222222222222222222222222222222222222222"},
            {"name": "evil", "path": "../etc/passwd", "size": 1, "sha256": "3333333333333333333333333333333333333333333333333333333333333333"}]},
        {"tag": "sdk-11cd4438f756aa5ed1fb90802dfde0cf7a9e38be", "files": []}]}"#;

    #[test]
    fn a_mirror_build_lists_as_a_nightly_with_its_files_from_the_catalog() {
        let builds = parse(CATALOG.as_bytes(), "https://dl.test").unwrap();
        let tag = "nightly-2026-12-06-11cd443-mirror.2";
        assert!(is_mirror_tag(tag) && !is_mirror_tag("nightly-2026-11-22-f1bb66f"));
        let file = file_in(&builds, tag, "horizon-linux-x86_64.tar.gz").unwrap();
        assert_eq!(
            file.url,
            "https://dl.test/objects/bb?file=/horizon-linux-x86_64.tar.gz"
        );
        assert_eq!(file.size, 7);
        // A path out of the base is never read.
        assert!(file_in(&builds, tag, "evil").is_none());
        let main = serde_json::json!([{"tag_name": "nightly", "name": "Nightly 2026-11-22 · f1bb66f"}]);
        let list = with_builds(main, &builds);
        let added = &list[1];
        assert_eq!(added["tag_name"], tag);
        assert_eq!(added["name"], "Nightly 2026-12-06 · 11cd443");
        // Its game file only: not the checksum list, not the path out of the base.
        assert_eq!(added["assets"].as_array().unwrap().len(), 1, "{added}");
        assert_eq!(list.as_array().unwrap().len(), 2, "the SDK is not a game build");
        // One the main list already has is not added twice.
        let both = with_builds(list.clone(), &builds);
        assert_eq!(both.as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_nightly_mirror_tag_reads_as_its_plain_version() {
        assert_eq!(
            plain_version("nightly-2026-12-06-11cd443-mirror.2"),
            "nightly-2026-12-06-11cd443"
        );
        assert_eq!(plain_version("nightly-2026-12-06-11cd443"), "nightly-2026-12-06-11cd443");
        assert_eq!(plain_version("v0.2.97"), "v0.2.97");
        assert_eq!(plain_version("nightly-2026-12-06-11cd443-mirror."), "nightly-2026-12-06-11cd443-mirror.");
    }

    #[test]
    fn the_catalog_vouches_for_a_mirror_build_by_either_name_and_only_for_its_hash() {
        let builds = parse(CATALOG.as_bytes(), "https://dl.example").unwrap();
        let file = "horizon-linux-x86_64.tar.gz";
        let good = "2222222222222222222222222222222222222222222222222222222222222222";
        assert!(vouches_in(&builds, "nightly-2026-12-06-11cd443-mirror.2", file, good));
        assert!(vouches_in(&builds, "nightly-2026-12-06-11cd443", file, good));
        assert!(!vouches_in(&builds, "nightly-2026-12-06-11cd443", file, &"2".repeat(63)));
        assert!(!vouches_in(&builds, "nightly-2026-12-05-11cd443", file, good));
    }

    #[test]
    fn a_catalog_counts_only_signed_by_a_mirror_key() {
        // Made with openssl: an Ed25519 key, and its signature over DOMAIN and BYTES.
        const BYTES: &[u8] = br#"{"format": 1, "releases": []}"#;
        const SIGNATURE: &str =
            "qsdj8N2fsFRPINJXRR8LuQuJKBRgKKp8HaHPyFqdcvrk8boF7WnSdmE7JORBxIvsnnI69aYxumXIS0vEzsAcAA==";
        let key = horizon_release_sign::parse_keys("sHHOc/UatuHKp1a/BGhh+10a5UIm9nw9UnC+SpBo20A=")
            .unwrap();
        assert!(signed_by(BYTES, SIGNATURE, &key));
        assert!(!signed_by(br#"{"format": 2, "releases": []}"#, SIGNATURE, &key));
        assert!(!signed_by(BYTES, SIGNATURE, &[]));
        // Upstream's mirror key is built in, and this test key is not it.
        assert_eq!(keys().len(), 1);
        assert!(!signed(BYTES, SIGNATURE));
    }
}
