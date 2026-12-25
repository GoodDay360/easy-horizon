//! easy-horizon: this launcher's own updates. Upstream's launcher takes its updates from upstream's
//! signed releases list, which would replace this launcher with upstream's. This one updates only
//! from its own repository's GitHub releases ([`horizon_addresses::EASY_REPO`]): each release's
//! `SHA256SUMS` must be signed for its tag by this repository's key (`easy-release-keys.txt`), and
//! the archive is taken at the SHA-256 those sums give. Upstream's staging, handoff and placing code
//! does the rest, as for its own updates.
use crate::backend::{self, Pinned, Release, Staged};
use horizon_release_sign::{SIGNATURE, SUMS};
use std::io::Read;
use std::path::Path;

/// The most the release list's answer is read to.
const MAX_LIST: u64 = 4 << 20;

/// This repository's release files, as a base for [`horizon_release_sign::dist::fill`].
fn base() -> String {
    format!(
        "https://github.com/{}/releases/download/{{tag}}/{{file}}",
        horizon_addresses::EASY_REPO
    )
}

/// This repository's published launcher releases with the archive `asset`, newest first; none
/// while GitHub can't be read.
pub fn releases(asset: Option<&str>) -> Vec<Release> {
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=30",
        horizon_addresses::EASY_REPO
    );
    match read_json(&url) {
        Ok(list) => parse(&list, asset),
        Err(why) => {
            eprintln!("Easy Horizon: its launcher releases can't be read: {why}");
            Vec::new()
        }
    }
}

fn read_json(url: &str) -> Result<serde_json::Value, String> {
    let response = crate::dist::open(url)?.ok_or_else(|| format!("{url} answered 404"))?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_LIST)
        .read_to_end(&mut body)
        .map_err(|e| format!("{url}: {e}"))?;
    serde_json::from_slice(&body).map_err(|e| format!("{url}: {e}"))
}

/// The launcher releases in GitHub's answer `list`, newest first: published (no draft, no
/// pre-release), tagged `launcher@X.Y.Z`, with `asset` when they have it.
fn parse(list: &serde_json::Value, asset: Option<&str>) -> Vec<Release> {
    let mut out: Vec<Release> = list
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["draft"] != true && r["prerelease"] != true)
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            backend::launcher_version(tag)?;
            let file = asset.and_then(|asset| {
                r["assets"]
                    .as_array()?
                    .iter()
                    .find(|a| a["name"].as_str() == Some(asset))
            });
            Some(Release {
                tag: tag.to_owned(),
                name: r["name"].as_str().unwrap_or(tag).to_owned(),
                body: r["body"].as_str().unwrap_or_default().to_owned(),
                date: r["published_at"]
                    .as_str()
                    .and_then(|d| d.get(..10))
                    .unwrap_or_default()
                    .to_owned(),
                time: r["published_at"]
                    .as_str()
                    .and_then(|d| d.get(11..16))
                    .unwrap_or_default()
                    .to_owned(),
                asset: file.map(|a| {
                    (
                        horizon_release_sign::dist::fill(&base(), tag, asset.unwrap_or_default()),
                        a["size"].as_u64().unwrap_or(0),
                    )
                }),
                withdrawn: false,
                prerelease: false,
                nightly: None,
                minecraft: None,
            })
        })
        .collect();
    out.sort_by(|a, b| backend::compare_launcher_versions(&b.tag, &a.tag));
    out
}

/// Whether `tag` is a launcher release newer than the launcher `own`.
fn offered(tag: &str, own: &str) -> Result<(), String> {
    if backend::launcher_version(tag).is_none()
        || backend::compare_launcher_versions(tag, own).is_le()
    {
        return Err(format!("{tag} is not an Easy Horizon launcher update."));
    }
    Ok(())
}

/// The SHA-256 the `sums` of release `tag` give for `asset`, once this repository's key is found to
/// have signed them for `tag`.
fn signed_sha256(tag: &str, asset: &str, sums: &[u8], signature: &[u8]) -> Result<String, String> {
    let keys = horizon_release_sign::trusted_keys_for(horizon_addresses::EASY_REPO);
    let signature = String::from_utf8_lossy(signature);
    horizon_release_sign::verify(tag, sums, &signature, &keys)?
        .into_iter()
        .find(|(name, _)| name == asset)
        .map(|(_, sha256)| sha256)
        .ok_or_else(|| format!("{tag}'s signed {SUMS} doesn't list {asset}."))
}

/// The launcher archive `asset` of release `tag`, as an update for the launcher `own`, with the
/// `SHA256SUMS` and signature that prove it (kept with the stage, and checked again by
/// [`offered_stage`] before it goes in).
pub(crate) fn pinned(tag: &str, own: &str, asset: &str) -> Result<(Pinned, [Vec<u8>; 2]), String> {
    offered(tag, own)?;
    let bases = vec![base()];
    let (sha256, proof) =
        crate::dist::small_set_from(&bases, tag, &[SUMS, SIGNATURE], crate::dist::MAX_SUMS, |f| {
            let [sums, signature] = [&f[0], &f[1]].map(|f| f.clone().unwrap_or_default());
            Ok((signed_sha256(tag, asset, &sums, &signature)?, [sums, signature]))
        })?
        .ok_or_else(|| format!("{tag} has no {SUMS} on GitHub."))?;
    Ok((
        Pinned {
            bases,
            tag: tag.to_owned(),
            name: asset.to_owned(),
            sha256,
            size: None,
        },
        proof,
    ))
}

/// `staged` as its own proof still holds for the launcher `own`: the stage's `SHA256SUMS` and
/// signature checked again with this repository's key, and the archive's SHA-256 taken from them,
/// never from whoever started the handoff.
pub(crate) fn offered_stage(work: &Path, staged: &Staged, own: &str) -> Result<Staged, String> {
    let stage = backend::stage_folder(work, &staged.payload).ok_or_else(|| {
        format!(
            "{} is not a launcher update this launcher downloaded.",
            staged.payload.display()
        )
    })?;
    offered(&staged.tag, own)?;
    let asset = backend::launcher_asset().unwrap_or_default();
    let read = |name| std::fs::read(stage.join(name)).map_err(|e| e.to_string());
    let sha256 = signed_sha256(&staged.tag, asset, &read(SUMS)?, &read(SIGNATURE)?)?;
    Ok(Staged {
        sha256,
        ..staged.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_published_launcher_releases_are_offered_newest_first() {
        let list = serde_json::json!([
            {"tag_name": "launcher@1.0.3", "published_at": "2026-12-08T15:05:56Z",
             "assets": [{"name": "easy-horizon-linux-x86_64.tar.gz", "size": 9}]},
            {"tag_name": "launcher@1.0.10", "published_at": "2026-12-10T08:00:00Z",
             "assets": [{"name": "easy-horizon-linux-x86_64.tar.gz", "size": 7}]},
            {"tag_name": "launcher@1.0.11", "draft": true, "assets": []},
            {"tag_name": "launcher@1.0.12", "prerelease": true, "assets": []},
            {"tag_name": "nightly-2026-12-06-11cd443", "assets": []}
        ]);
        let found = parse(&list, Some("easy-horizon-linux-x86_64.tar.gz"));
        let tags: Vec<_> = found.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["launcher@1.0.10", "launcher@1.0.3"]);
        assert_eq!(
            found[0].asset,
            Some((
                "https://github.com/GoodDay360/easy-horizon/releases/download/launcher@1.0.10/easy-horizon-linux-x86_64.tar.gz".into(),
                7
            ))
        );
        assert_eq!((found[1].date.as_str(), found[1].time.as_str()), ("2026-12-08", "15:05"));
    }

    #[test]
    fn an_update_is_taken_only_at_what_this_repositorys_key_signed() {
        let tag = "launcher@1.0.4";
        let asset = "easy-horizon-windows-x64.zip";
        let sums = horizon_release_sign::sums_file(&[(asset.into(), "ab".repeat(32))]);
        // Nobody holds this repository's key in a test: any signature is refused.
        let stranger = horizon_release_sign::SigningKey::generate().unwrap().0;
        let signature = stranger.sign(tag, sums.as_bytes());
        assert!(signed_sha256(tag, asset, sums.as_bytes(), signature.as_bytes()).is_err());
        // Only a strictly newer launcher release is an update.
        assert!(offered(tag, "launcher@1.0.3").is_ok());
        assert!(offered(tag, "launcher@1.0.4").is_err());
        assert!(offered("nightly-2026-12-06-11cd443", "launcher@1.0.3").is_err());
    }
}
