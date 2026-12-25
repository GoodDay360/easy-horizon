//! easy-horizon: automatic game-file setup for `horizon-server`.
//!
//! On a start with no prepared game files, the server downloads the pinned Minecraft version from
//! Mojang's public servers into a cache and assembles it without Java from published computed
//! tables (`horizon-facts-<version>.zip`, verified by SHA-256) plus the client jar and assets.
//! When tables for that version aren't published, it falls back to downloading the server jar,
//! libraries and Mojang's Java runtime and running `horizon-prepare`. The prepared folder is
//! swapped into the first place the server reads game files from. Nothing of Mojang's is bundled;
//! this only fetches the version the server is already pinned to at runtime.

use crate::import_resources;
use horizon_server_launch::{self as launch, config::Config};
use serde_json::Value;
use sha1::{Digest, Sha1};
use sha2::Sha256;
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

const OBJECTS: &str = "https://resources.download.minecraft.net";
const VERSION_MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const JAVA_RUNTIMES: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const MAX_METADATA: u64 = 64 << 20;
const MAX_FILE: u64 = 1 << 30;
const FACTS_SCHEMA: i64 = 1;

/// Ensures the server in `dir` has complete prepared game files. When they are missing or
/// incomplete, downloads the pinned Minecraft version from Mojang and installs it where the
/// server reads it. Uses published no-Java facts when available; otherwise prepares with Java.
/// Already prepared files make this a no-op.
pub fn ensure(dir: &Path) -> Result<(), String> {
    if prepared(dir)?.is_none() {
        return Ok(());
    }
    let _prepare_lock = lock_prepare(dir)?;
    let Some((config, program)) = prepared(dir)? else {
        return Ok(());
    };
    let program_dir = program
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", program.display()))?;
    let version = launch::GAME_VERSION;
    let cache = cache_dir(program_dir, version);
    fs::create_dir_all(&cache).map_err(|e| format!("{}: {e}", cache.display()))?;

    let destination = destination_for(&config, dir, &program, version)?;
    let parent = destination
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", destination.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let name = destination.file_name().map_or_else(
        || "resources".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let _destination_lock = lock_path(
        &parent.join(format!(".{name}.auto.lock")),
        "Waiting for another horizon-server process to finish preparing the game files…",
    )?;
    cleanup_before_prepare(&destination, parent, &name);
    let staging = parent.join(format!(".{name}.auto-{}", std::process::id()));
    remove_path(&staging);

    let facts_agent = agent();
    let mut facts_error = None;
    let facts = match load_facts_entry(&facts_agent, &cache, version) {
        Ok(found) => found,
        Err(error) => {
            eprintln!(
                "Note: could not load published no-Java game tables for Minecraft {version}: {error}"
            );
            facts_error = Some(error);
            None
        }
    };
    let result = match &facts {
        Some(entry) => match prepare_with_facts(entry, &facts_agent, &cache, version, &staging) {
            Ok(()) => Ok(()),
            Err(error) => {
                eprintln!("Could not assemble game files from published tables: {error}");
                remove_path(&staging);
                match prepare_with_java(&cache, version, &program, &staging) {
                    Ok(()) => {
                        println!("Preparing with Java succeeded instead.");
                        Ok(())
                    }
                    Err(java_error) => Err(format!(
                        "no-Java setup failed: {error}\nJava preparation also failed: {java_error}"
                    )),
                }
            }
        },
        None => {
            println!(
                "No published no-Java game tables for Minecraft {version}; preparing with Java…"
            );
            match prepare_with_java(&cache, version, &program, &staging) {
                Ok(()) => Ok(()),
                Err(java_error) => match facts_error {
                    Some(error) => Err(format!("{java_error}\nNo-Java setup unavailable: {error}")),
                    None => Err(java_error),
                },
            }
        }
    };
    if let Err(error) = result {
        remove_path(&staging);
        return Err(error);
    }
    let problems = import_resources::problems(&staging);
    if !problems.is_empty() {
        remove_path(&staging);
        return Err(format!(
            "the prepared game files are incomplete:\n  {}",
            problems.join("\n  ")
        ));
    }
    if let Err(error) = swap_in(&staging, &destination) {
        remove_path(&staging);
        return Err(error);
    }
    let resources = launch::resources(&config, dir, Some(&program))?;
    crate::engine::check_prepared(&resources)?;
    println!(
        "Game files ready in {} (Minecraft {})",
        resources.display(),
        version
    );
    Ok(())
}

#[derive(Clone, Debug)]
struct FactsEntry {
    url: String,
    sha256: String,
    sha1: String,
    size: Option<u64>,
    manifest_sha1: String,
    client_sha1: String,
}

fn valid_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_facts_manifest(bytes: &[u8], version: &str) -> Result<Option<FactsEntry>, String> {
    let json: Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("server-facts.json is not valid JSON: {e}"))?;
    if json.get("schema").and_then(Value::as_i64) != Some(FACTS_SCHEMA) {
        return Err("server-facts.json has an unknown schema".into());
    }
    let Some(entry) = json
        .get("versions")
        .and_then(|versions| versions.get(version))
    else {
        return Ok(None);
    };
    let field = |key: &str| -> Result<String, String> {
        entry
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("server-facts.json entry for {version} has no {key}"))
    };
    let url = field("url")?;
    let sha256 = field("sha256")?.to_ascii_lowercase();
    let sha1 = field("sha1")?.to_ascii_lowercase();
    let manifest_sha1 = field("manifest_sha1")?.to_ascii_lowercase();
    let client_sha1 = field("client_sha1")?.to_ascii_lowercase();
    if !valid_hex(&sha256, 64) {
        return Err(format!(
            "server-facts.json {version} sha256 is not 64 hex digits"
        ));
    }
    if !valid_hex(&sha1, 40) || !valid_hex(&manifest_sha1, 40) || !valid_hex(&client_sha1, 40) {
        return Err(format!(
            "server-facts.json {version} has an invalid SHA-1 pin"
        ));
    }
    Ok(Some(FactsEntry {
        url,
        sha256,
        sha1,
        size: entry.get("size").and_then(Value::as_u64),
        manifest_sha1,
        client_sha1,
    }))
}

fn load_facts_entry(
    agent: &ureq::Agent,
    cache: &Path,
    version: &str,
) -> Result<Option<FactsEntry>, String> {
    let cache_file = cache
        .parent()
        .map(|parent| parent.join("server-facts.json"));
    let source = std::env::var("HORIZON_SERVER_FACTS_MANIFEST")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| horizon_addresses::SERVER_FACTS.to_string());
    let fresh = if source.starts_with("http://") || source.starts_with("https://") {
        fetch_bytes(agent, &source)
    } else {
        fs::read(&source).map_err(|e| format!("{source}: {e}"))
    };
    let (bytes, fresh) = match fresh {
        Ok(bytes) => (bytes, true),
        Err(error) => match cache_file.as_deref().and_then(|path| fs::read(path).ok()) {
            Some(cached) => {
                eprintln!("Using the cached server-facts.json manifest: {error}");
                (cached, false)
            }
            None => return Err(error),
        },
    };
    let entry = parse_facts_manifest(&bytes, version)?;
    if fresh && let Some(path) = &cache_file {
        let temp = path.with_extension(format!("json.tmp-{}", std::process::id()));
        if fs::write(&temp, &bytes).is_ok() {
            #[cfg(windows)]
            let _ = fs::remove_file(path);
            let _ = fs::rename(&temp, path);
            let _ = fs::remove_file(&temp);
        }
    }
    Ok(entry)
}

fn facts_archive_path(cache: &Path, version: &str) -> PathBuf {
    cache.join(format!("horizon-facts-{version}.zip"))
}

fn sha256_file(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn ensure_facts_archive(
    agent: &ureq::Agent,
    entry: &FactsEntry,
    path: &Path,
) -> Result<(), String> {
    if path.is_file() && sha256_file(path).as_deref() == Some(entry.sha256.as_str()) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if entry.url.starts_with("http://") || entry.url.starts_with("https://") {
        let spec = FileSpec {
            url: entry.url.clone(),
            sha1: entry.sha1.clone(),
            size: entry.size,
            path: path.to_path_buf(),
        };
        download_file(agent, &spec)?;
    } else if entry.url.contains("://") {
        return Err(format!("unsupported facts URL scheme: {}", entry.url));
    } else {
        let source = Path::new(&entry.url);
        let metadata = fs::metadata(source).map_err(|e| format!("{}: {e}", entry.url))?;
        if !metadata.is_file() {
            return Err(format!("{} is not a file", entry.url));
        }
        if let Some(size) = entry.size.filter(|&size| size != metadata.len()) {
            return Err(format!(
                "{}: {} bytes, expected {size}",
                entry.url,
                metadata.len()
            ));
        }
        let temp = path.with_extension(format!("zip.part-{}", std::process::id()));
        if let Err(error) = fs::copy(source, &temp) {
            let _ = fs::remove_file(&temp);
            return Err(format!("{}: {error}", entry.url));
        }
        #[cfg(windows)]
        let _ = fs::remove_file(path);
        if let Err(error) = fs::rename(&temp, path) {
            let _ = fs::remove_file(&temp);
            return Err(format!("{}: {error}", path.display()));
        }
    }
    let actual = sha256_file(path)
        .ok_or_else(|| format!("{}: cannot read the facts archive", path.display()))?;
    if actual != entry.sha256 {
        let _ = fs::remove_file(path);
        return Err(format!(
            "{}: sha256 is {actual}, expected {}",
            entry.url, entry.sha256
        ));
    }
    if sha1_file(path).as_deref() != Some(entry.sha1.as_str()) {
        let _ = fs::remove_file(path);
        return Err(format!(
            "{}: sha1 differs from server-facts.json",
            entry.url
        ));
    }
    Ok(())
}

fn prepare_with_facts(
    entry: &FactsEntry,
    agent: &ureq::Agent,
    cache: &Path,
    version: &str,
    staging: &Path,
) -> Result<(), String> {
    println!(
        "Game files need preparing: downloading Minecraft {version} from Mojang (no Java needed)…"
    );
    let (facts, client_jar, asset_index) = {
        let _download_lock = lock_cache(cache)?;
        let facts = facts_archive_path(cache, version);
        ensure_facts_archive(agent, entry, &facts)?;
        let lock = Lock {
            version: version.to_string(),
            manifest_sha1: entry.manifest_sha1.clone(),
            accepted_manifest_sha1: Vec::new(),
            accepted_asset_index_sha1: Vec::new(),
            client_sha1: entry.client_sha1.clone(),
            server_sha1: String::new(),
            java_major: 0,
        };
        let manifest = download_minecraft(&lock, cache, true)?;
        let index_id = manifest
            .get("assetIndex")
            .and_then(|index| index.get("id"))
            .and_then(Value::as_str)
            .ok_or("Mojang's version file has no asset index id")?
            .to_string();
        let client_jar = cache
            .join("versions")
            .join(version)
            .join(format!("{version}.jar"));
        let asset_index = cache
            .join("assets/indexes")
            .join(format!("{index_id}.json"));
        (facts, client_jar, asset_index)
    };
    let assets_dir = cache.join("assets");
    let log = |line: &str| println!("{line}");
    let progress = |_fraction: f32| {};
    let sources = horizon_platform::prepare::facts::Sources {
        facts: &facts,
        client_jar: &client_jar,
        asset_index: &asset_index,
        assets_dir: Some(&assets_dir),
    };
    println!("Assembling the server game files without Java…");
    horizon_platform::prepare::facts::assemble(&sources, staging, &log, &progress)?;
    Ok(())
}

fn prepare_with_java(
    cache: &Path,
    version: &str,
    program: &Path,
    staging: &Path,
) -> Result<(), String> {
    let (prepare, root) = find_preparer(program)?;
    let lock = read_lock(&root)?;
    if lock.version != version {
        return Err(format!(
            "research-lock.json pins Minecraft {}, but this server needs {version}",
            lock.version
        ));
    }
    let java_home = {
        let _download_lock = lock_cache(cache)?;
        println!(
            "Game files need preparing: downloading Minecraft {version} from Mojang (one time)…"
        );
        let manifest = download_minecraft(&lock, cache, false)?;
        ensure_java(&manifest, &lock, cache)?
    };
    run_prepare(&prepare, &root, cache, &lock, staging, java_home.as_deref())
}

#[derive(Debug)]
struct Lock {
    version: String,
    manifest_sha1: String,
    accepted_manifest_sha1: Vec<String>,
    accepted_asset_index_sha1: Vec<String>,
    client_sha1: String,
    server_sha1: String,
    java_major: i64,
}

impl Lock {
    fn manifest_accepted(&self, checksum: &str) -> bool {
        self.manifest_sha1 == checksum
            || self
                .accepted_manifest_sha1
                .iter()
                .any(|value| value == checksum)
    }
}

fn read_lock(root: &Path) -> Result<Lock, String> {
    let path = root.join("research-lock.json");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let json: Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let game = json
        .get("minecraft")
        .ok_or_else(|| format!("{} has no minecraft section", path.display()))?;
    let text = |key: &str| -> Result<String, String> {
        game.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("{} has no minecraft.{key}", path.display()))
    };
    let list = |key: &str| -> Vec<String> {
        game.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let java_major = game
        .get("java_major")
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("{} has no minecraft.java_major", path.display()))?;
    Ok(Lock {
        version: text("version")?,
        manifest_sha1: text("manifest_sha1")?,
        accepted_manifest_sha1: list("accepted_manifest_sha1"),
        accepted_asset_index_sha1: list("accepted_asset_index_sha1"),
        client_sha1: text("client_sha1")?,
        server_sha1: text("server_sha1")?,
        java_major,
    })
}

/// The already resolved config and program when the game files are missing or incomplete; `None`
/// when they are ready and nothing needs doing.
fn prepared(dir: &Path) -> Result<Option<(Config, PathBuf)>, String> {
    let config = Config::load(dir)?;
    let program = launch::program(&config, dir)?;
    if let Ok(resources) = launch::resources(&config, dir, Some(&program))
        && import_resources::problems(&resources).is_empty()
    {
        return Ok(None);
    }
    Ok(Some((config, program)))
}

fn lock_path(path: &Path, waiting: &str) -> Result<fs::File, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let file = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut announced = false;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(fs::TryLockError::WouldBlock) => {
                if !announced {
                    println!("{waiting}");
                    let _ = std::io::stdout().flush();
                    announced = true;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(fs::TryLockError::Error(e)) => {
                return Err(format!("{}: {e}", path.display()));
            }
        }
    }
}

/// One preparation at a time per server folder: a double-clicked `start` doesn't prepare twice.
fn lock_prepare(dir: &Path) -> Result<fs::File, String> {
    lock_path(
        &dir.join(".horizon/auto-resources.lock"),
        "Waiting for another horizon-server process to finish preparing the game files…",
    )
}

/// One download at a time per Minecraft cache: two servers starting together share it.
fn lock_cache(cache: &Path) -> Result<fs::File, String> {
    lock_path(
        &cache.join(".download.lock"),
        "Waiting for another Horizon server to finish downloading Mojang's files…",
    )
}

/// Where automatic setup puts prepared resources: beside the game program (with the same
/// `[engine] resources` and existing `resources/` overrides `launch::resources` checks).
fn destination_for(
    config: &Config,
    dir: &Path,
    program: &Path,
    version: &str,
) -> Result<PathBuf, String> {
    if !config.engine.resources.is_empty() {
        return Ok(dir.join(&config.engine.resources));
    }
    let server_resources = dir.join("resources");
    if server_resources.join("horizon-resources.json").is_file() {
        return Ok(server_resources);
    }
    let program_dir = program
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", program.display()))?;
    Ok(program_dir.join(".local/horizon-client").join(version))
}

fn remove_path(path: &Path) {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => {
            let _ = fs::remove_dir_all(path);
        }
        Ok(_) => {
            let _ = fs::remove_file(path);
        }
        Err(_) => {}
    }
}

/// Recovers an interrupted swap, and removes stale staging folders left by killed preparations.
fn cleanup_before_prepare(destination: &Path, parent: &Path, name: &str) {
    let previous_prefix = format!(".{name}.previous-");
    let auto_prefix = format!(".{name}.auto-");
    let entries = || {
        fs::read_dir(parent)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    let mut previous: Vec<PathBuf> = entries()
        .into_iter()
        .filter(|path| {
            path.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(&previous_prefix))
        })
        .collect();
    previous.sort();
    if destination.symlink_metadata().is_err()
        && let Some(last) = previous.pop()
    {
        let _ = fs::rename(last, destination);
    }
    for path in previous {
        remove_path(&path);
    }
    for path in entries() {
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(&auto_prefix))
        {
            remove_path(&path);
        }
    }
}

fn executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Finds `horizon-prepare` and the release/checkout folder holding `research-lock.json`,
/// `exporters/` and the exporter sources.
fn find_preparer(program: &Path) -> Result<(PathBuf, PathBuf), String> {
    let exe = std::env::current_exe().map_err(|e| format!("current executable: {e}"))?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    for path in [&exe, program] {
        if let Some(parent) = path.parent() {
            dirs.push(parent.to_path_buf());
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    let prepare_name = format!("horizon-prepare{}", std::env::consts::EXE_SUFFIX);
    let mut candidates = Vec::new();
    for dir in &dirs {
        let candidate = dir.join(&prepare_name);
        if executable_file(&candidate) && !candidates.contains(&candidate) {
            candidates.push(candidate);
        }
    }
    for candidate in &candidates {
        let Some(parent) = candidate.parent() else {
            continue;
        };
        for root in parent.ancestors().take(5) {
            if root.join("research-lock.json").is_file()
                && root.join("mods/horizon/src/test/java").is_dir()
                && root.join("crates/horizon-prepare").is_dir()
            {
                return Ok((candidate.clone(), root.to_path_buf()));
            }
        }
    }
    Err(format!(
        "no horizon-prepare program found (looked beside {} and on PATH); install a Horizon server release or build horizon-prepare",
        exe.display()
    ))
}

fn cache_dir(program_dir: &Path, version: &str) -> PathBuf {
    if let Some(cache) =
        std::env::var_os("HORIZON_SERVER_MINECRAFT_CACHE").filter(|v| !v.is_empty())
    {
        return PathBuf::from(cache).join(version);
    }
    program_dir.join(".local/minecraft-cache").join(version)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(concat!("horizon-server/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build()
}

fn fetch_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        let result = (|| -> Result<Vec<u8>, String> {
            let response = agent
                .get(url)
                .call()
                .map_err(|error| format!("{url}: {error}"))?;
            let mut body = Vec::new();
            response
                .into_reader()
                .take(MAX_METADATA + 1)
                .read_to_end(&mut body)
                .map_err(|error| format!("{url}: {error}"))?;
            if body.len() as u64 > MAX_METADATA {
                return Err(format!(
                    "{url}: metadata is larger than {} MiB",
                    MAX_METADATA >> 20
                ));
            }
            Ok(body)
        })();
        match result {
            Ok(body) => return Ok(body),
            Err(error) => {
                last = error;
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(500 * (attempt + 1) as u64));
                }
            }
        }
    }
    Err(last)
}

fn fetch_checked(agent: &ureq::Agent, url: &str, sha1: &str) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        match fetch_bytes(agent, url) {
            Ok(body) => {
                let actual = sha1_hex(&body);
                if actual == sha1 {
                    return Ok(body);
                }
                last = format!("{url}: checksum is {actual}, expected {sha1}");
            }
            Err(error) => last = error,
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(500 * (attempt + 1) as u64));
        }
    }
    Err(last)
}

fn sha1_hex(data: &[u8]) -> String {
    Sha1::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn sha1_file(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hash = Sha1::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Clone)]
struct FileSpec {
    url: String,
    sha1: String,
    size: Option<u64>,
    path: PathBuf,
}

impl FileSpec {
    fn complete(&self) -> bool {
        self.path.is_file()
            && self
                .size
                .is_none_or(|size| fs::metadata(&self.path).is_ok_and(|m| m.len() == size))
            && sha1_file(&self.path).as_deref() == Some(self.sha1.as_str())
    }
}

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn download_file(agent: &ureq::Agent, spec: &FileSpec) -> Result<(), String> {
    if spec.complete() {
        return Ok(());
    }
    if let Some(parent) = spec.path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut last = String::new();
    for attempt in 0..3 {
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp = spec.path.with_extension(format!(
            "{}.part-{}-{n}",
            spec.path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("file"),
            std::process::id()
        ));
        let result = (|| -> Result<(), String> {
            let response = agent
                .get(&spec.url)
                .call()
                .map_err(|e| format!("{}: {e}", spec.url))?;
            let mut reader = response.into_reader();
            let mut file =
                fs::File::create(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
            let mut hash = Sha1::new();
            let mut total = 0u64;
            let mut buffer = [0u8; 64 * 1024];
            loop {
                let n = reader
                    .read(&mut buffer)
                    .map_err(|e| format!("{}: {e}", spec.url))?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total > MAX_FILE || spec.size.is_some_and(|size| total > size) {
                    return Err(format!(
                        "{}: larger than the {} bytes Mojang lists",
                        spec.url,
                        spec.size.unwrap_or(MAX_FILE)
                    ));
                }
                hash.update(&buffer[..n]);
                file.write_all(&buffer[..n])
                    .map_err(|e| format!("{}: {e}", temp.display()))?;
            }
            let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if actual != spec.sha1 {
                return Err(format!(
                    "{}: checksum is {actual}, expected {}",
                    spec.url, spec.sha1
                ));
            }
            if let Some(size) = spec.size.filter(|&size| size != total) {
                return Err(format!("{}: {} bytes, expected {size}", spec.url, total));
            }
            drop(file);
            #[cfg(windows)]
            let _ = fs::remove_file(&spec.path);
            fs::rename(&temp, &spec.path).map_err(|e| format!("{}: {e}", spec.path.display()))?;
            Ok(())
        })();
        if result.is_ok() {
            return Ok(());
        }
        let _ = fs::remove_file(&temp);
        last = result.unwrap_err();
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(500 * (attempt + 1) as u64));
        }
    }
    Err(last)
}

fn download_all(agent: &ureq::Agent, files: &[FileSpec], label: &str) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let total = files.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let error = Mutex::new(None::<String>);
    let printed = Mutex::new(0usize);
    let workers = total.clamp(1, 16);
    let step = (total / 20).max(1);
    let agents: Vec<ureq::Agent> = (0..workers).map(|_| agent.clone()).collect();
    std::thread::scope(|scope| {
        for worker in &agents {
            let worker = worker.clone();
            let next = &next;
            let done = &done;
            let error = &error;
            let printed = &printed;
            scope.spawn(move || {
                loop {
                    if error.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                        break;
                    }
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(spec) = files.get(index) else {
                        break;
                    };
                    if let Err(why) = download_file(&worker, spec) {
                        let mut first = error.lock().unwrap_or_else(|e| e.into_inner());
                        if first.is_none() {
                            *first = Some(why);
                        }
                        break;
                    }
                    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                    let mut last = printed.lock().unwrap_or_else(|e| e.into_inner());
                    if finished == total || finished == 1 || finished >= *last + step {
                        *last = finished;
                        println!("{label}: {finished} / {total} files");
                        let _ = std::io::stdout().flush();
                    }
                }
            });
        }
    });
    if let Some(error) = error.into_inner().unwrap_or_else(|e| e.into_inner()) {
        return Err(error);
    }
    Ok(())
}

fn text(value: &Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("Mojang's file has no {key}"))
}

fn safe_relative(path: &str) -> Result<PathBuf, String> {
    if path.contains('\\')
        || !Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(format!("unsafe path in Mojang's file: {path:?}"));
    }
    Ok(PathBuf::from(path))
}

fn fetch_manifest(agent: &ureq::Agent, lock: &Lock) -> Result<Vec<u8>, String> {
    let version = &lock.version;
    let pinned = format!(
        "https://piston-meta.mojang.com/v1/packages/{}/{version}.json",
        lock.manifest_sha1
    );
    let pinned_error = match fetch_bytes(agent, &pinned) {
        Ok(bytes) if lock.manifest_accepted(&sha1_hex(&bytes)) => return Ok(bytes),
        Ok(bytes) => format!(
            "{pinned}: checksum is {}, not the version research-lock.json pins",
            sha1_hex(&bytes)
        ),
        Err(error) => error,
    };
    // A reissued version JSON may live at the URL the live version list gives.
    let list = fetch_bytes(agent, VERSION_MANIFEST)
        .and_then(|body| serde_json::from_slice::<Value>(&body).map_err(|e| e.to_string()))?;
    let entry = list["versions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v.get("id").and_then(Value::as_str) == Some(version.as_str()));
    let Some(entry) = entry else {
        return Err(format!(
            "Minecraft {version} is not in Mojang's version list ({pinned_error})"
        ));
    };
    let sha1 = text(entry, "sha1")?;
    if !lock.manifest_accepted(&sha1) {
        return Err(format!(
            "Mojang lists a different {version} version file than research-lock.json pins ({pinned_error})"
        ));
    }
    fetch_checked(agent, &text(entry, "url")?, &sha1)
}

fn download_minecraft(lock: &Lock, cache: &Path, client_only: bool) -> Result<Value, String> {
    let agent = agent();
    let version = &lock.version;
    let versions = cache.join("versions").join(version);
    fs::create_dir_all(&versions).map_err(|e| format!("{}: {e}", versions.display()))?;
    let manifest_path = versions.join(format!("{version}.json"));
    let cached_manifest = manifest_path.is_file().then(|| {
        fs::read(&manifest_path)
            .ok()
            .filter(|bytes| lock.manifest_accepted(&sha1_hex(bytes)))
    });
    let manifest_bytes = match cached_manifest {
        Some(Some(bytes)) => bytes,
        _ => {
            let bytes = fetch_manifest(&agent, lock)?;
            fs::write(&manifest_path, &bytes)
                .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
            bytes
        }
    };
    let manifest: Value =
        serde_json::from_slice(&manifest_bytes).map_err(|e| format!("{version}.json: {e}"))?;
    let mut files = Vec::new();

    // Client jar.
    let client = &manifest["downloads"]["client"];
    files.push(FileSpec {
        url: text(client, "url")?,
        sha1: lock.client_sha1.clone(),
        size: client.get("size").and_then(Value::as_u64),
        path: versions.join(format!("{version}.jar")),
    });
    if !client_only {
        // Server jar.
        let server = &manifest["downloads"]["server"];
        let server_path = versions.join(format!("{version}-server.jar"));
        files.push(FileSpec {
            url: text(server, "url")?,
            sha1: lock.server_sha1.clone(),
            size: server.get("size").and_then(Value::as_u64),
            path: server_path.clone(),
        });
        // Every client library in Maven layout. The preparer picks the ones for this OS; fetching all
        // keeps this downloader independent of launcher rule details in newer version JSONs.
        if let Some(libraries) = manifest.get("libraries").and_then(Value::as_array) {
            for library in libraries {
                let Some(artifact) = library
                    .get("downloads")
                    .and_then(|downloads| downloads.get("artifact"))
                    .filter(|artifact| !artifact.is_null())
                else {
                    continue;
                };
                files.push(FileSpec {
                    url: text(artifact, "url")?,
                    sha1: text(artifact, "sha1")?,
                    size: artifact.get("size").and_then(Value::as_u64),
                    path: cache
                        .join("libraries")
                        .join(safe_relative(&text(artifact, "path")?)?),
                });
            }
        }
    }
    let game_files = files.len();
    let asset_index = &manifest["assetIndex"];
    let index_id = text(asset_index, "id")?;
    let index_sha1 = text(asset_index, "sha1")?;
    if !lock.accepted_asset_index_sha1.is_empty()
        && !lock
            .accepted_asset_index_sha1
            .iter()
            .any(|accepted| accepted == &index_sha1)
    {
        return Err(format!(
            "Mojang's asset index checksum {index_sha1} is not one research-lock.json lists for {version}"
        ));
    }
    let index_path = cache
        .join("assets/indexes")
        .join(safe_relative(&format!("{index_id}.json"))?);
    if !index_path.is_file() || sha1_file(&index_path).as_deref() != Some(index_sha1.as_str()) {
        if let Some(parent) = index_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let body = fetch_checked(&agent, &text(asset_index, "url")?, &index_sha1)?;
        fs::write(&index_path, body).map_err(|e| format!("{}: {e}", index_path.display()))?;
    }
    let index: Value = serde_json::from_slice(
        &fs::read(&index_path).map_err(|e| format!("{}: {e}", index_path.display()))?,
    )
    .map_err(|e| format!("{index_id}.json: {e}"))?;
    let objects = index
        .get("objects")
        .and_then(Value::as_object)
        .ok_or("Mojang's asset index has no objects")?;
    let mut by_hash: HashMap<String, (Option<u64>, bool)> = HashMap::new();
    for (name, object) in objects {
        let hash = text(object, "hash")?;
        if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("bad asset hash {hash:?} in the asset index"));
        }
        let size = object.get("size").and_then(Value::as_u64);
        // A server has no audio: leave out assets only the sound bank references.
        let sound_only = name.starts_with("minecraft/sounds/");
        by_hash
            .entry(hash)
            .and_modify(|(kept_size, all_sound)| {
                if kept_size.is_none() {
                    *kept_size = size;
                }
                *all_sound &= sound_only;
            })
            .or_insert((size, sound_only));
    }
    let sound_objects = by_hash.values().filter(|(_, sound)| *sound).count();
    for (hash, (size, sound_only)) in by_hash {
        if sound_only {
            continue;
        }
        let rel = format!("{}/{}", &hash[..2], hash);
        files.push(FileSpec {
            url: format!("{OBJECTS}/{rel}"),
            sha1: hash,
            path: cache.join("assets/objects").join(rel),
            size,
        });
    }
    println!(
        "Downloading Minecraft {version} files from Mojang: {game_files} game files and {} assets \
         (skipping {sound_objects} sound files a server doesn't need)",
        files.len() - game_files
    );
    let _ = std::io::stdout().flush();
    download_all(&agent, &files, &format!("Minecraft {version}"))?;
    Ok(manifest)
}

fn java_platform() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "mac-os-arm64",
        ("macos", "x86_64") => "mac-os",
        ("linux", "x86_64") => "linux",
        ("linux", "x86") => "linux-i386",
        ("linux", "aarch64") => "linux-arm64",
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("windows", "x86") => "windows-x86",
        _ => return None,
    })
}

fn java_command(program: &Path) -> Command {
    let mut command = Command::new(program);
    for var in ["JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS", "JDK_JAVA_OPTIONS"] {
        command.env_remove(var);
    }
    command.stdin(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn java_major_of(java: &Path) -> Option<u32> {
    let output = java_command(java).arg("-version").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let version = text
        .split_whitespace()
        .skip_while(|w| *w != "version")
        .nth(1)?;
    let mut parts = version.trim_matches('"').split(['.', '-', '+', '_']);
    let first: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    Some(if first == 1 {
        parts.next().and_then(|p| p.parse().ok()).unwrap_or(0)
    } else {
        first
    })
}

/// The folders JDK installers put Java in, one home below, matching `horizon-prepare`'s search.
fn jdk_parents() -> Vec<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let mut parents = Vec::new();
    if cfg!(windows) {
        let vendors = [
            "Eclipse Adoptium",
            "Java",
            "Microsoft",
            "Zulu",
            "BellSoft",
            "Amazon Corretto",
            "Semeru",
            "OpenJDK",
        ];
        for base in ["ProgramFiles", "ProgramW6432"].into_iter().filter_map(var) {
            parents.extend(vendors.iter().map(|vendor| base.join(vendor)));
        }
    } else if cfg!(target_os = "macos") {
        parents.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        parents.extend(
            home.iter()
                .map(|h| h.join("Library/Java/JavaVirtualMachines")),
        );
    } else {
        parents.extend(["/usr/lib/jvm", "/usr/java", "/usr/local/lib/jvm"].map(PathBuf::from));
    }
    parents.extend(
        home.iter()
            .flat_map(|h| [h.join(".jdks"), h.join(".sdkman/candidates/java")]),
    );
    parents
}

fn installed_java_homes(parents: &[PathBuf]) -> Vec<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let mut homes: Vec<PathBuf> = parents
        .iter()
        .filter_map(|parent| fs::read_dir(parent).ok())
        .flatten()
        .flatten()
        .map(|entry| {
            let bundle = entry.path().join("Contents/Home");
            if bundle.is_dir() {
                bundle
            } else {
                entry.path()
            }
        })
        .filter(|home| home.join("bin").join(exe).is_file())
        .collect();
    homes.sort();
    homes.dedup();
    homes
}

fn system_java(major: i64) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let mut homes = Vec::new();
    if let Some(home) = std::env::var_os("JAVA_HOME").filter(|v| !v.is_empty()) {
        homes.push(PathBuf::from(home));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            if dir.file_name().is_none_or(|name| name != "bin")
                || (cfg!(target_os = "macos") && dir == Path::new("/usr/bin"))
            {
                continue;
            }
            if let Some(home) = dir.parent() {
                homes.push(home.to_path_buf());
            }
        }
    }
    if cfg!(target_os = "macos") {
        let mut command = java_command(Path::new("/usr/libexec/java_home"));
        command
            .args(["-v", &major.to_string()])
            .stderr(Stdio::null());
        if let Ok(output) = command.output()
            && output.status.success()
        {
            let home = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !home.is_empty() {
                homes.push(PathBuf::from(home));
            }
        }
    }
    homes.extend(installed_java_homes(&jdk_parents()));
    for home in homes {
        let java = home.join("bin").join(exe);
        if java.is_file() && java_major_of(&java).is_some_and(|found| i64::from(found) >= major) {
            return Some(home);
        }
    }
    None
}

/// Makes a Java runtime of at least the version's major available: an installed one first, else
/// Mojang's own runtime component downloaded into the cache. Returns its home when one was
/// downloaded (so `horizon-prepare` can use it even when it is not on PATH).
fn ensure_java(manifest: &Value, lock: &Lock, cache: &Path) -> Result<Option<PathBuf>, String> {
    if system_java(lock.java_major).is_some() {
        return Ok(None);
    }
    let Some(component) = manifest
        .get("javaVersion")
        .and_then(|j| j.get("component"))
        .and_then(Value::as_str)
    else {
        return Ok(None);
    };
    let platform = java_platform().ok_or(
        "Mojang has no Java runtime download for this computer; install Java 25 in JAVA_HOME or PATH, \
         or copy prepared game files with `horizon-server import-resources`",
    )?;
    let runtime = cache.join("runtime");
    let home = runtime.join(component).join(platform).join(component);
    let marker = runtime.join(format!("{component}-{platform}.ready"));
    let java_name = if cfg!(windows) { "java.exe" } else { "java" };
    let candidates = [home.join("jre.bundle/Contents/Home"), home.clone()];
    if marker.is_file() {
        for candidate in &candidates {
            let java = candidate.join("bin").join(java_name);
            if java.is_file()
                && java_major_of(&java).is_some_and(|found| i64::from(found) >= lock.java_major)
            {
                return Ok(Some(candidate.clone()));
            }
        }
    }
    let agent = agent();
    let index: Value = serde_json::from_slice(&fetch_bytes(&agent, JAVA_RUNTIMES)?)
        .map_err(|e| format!("Mojang's Java index: {e}"))?;
    let entry = index
        .get(platform)
        .and_then(|platform| platform.get(component))
        .and_then(|runtimes| runtimes.get(0))
        .filter(|entry| !entry.is_null())
        .ok_or_else(|| format!("Mojang has no {component} runtime for {platform}"))?;
    let meta = &entry["manifest"];
    let manifest: Value = serde_json::from_slice(&fetch_checked(
        &agent,
        &text(meta, "url")?,
        &text(meta, "sha1")?,
    )?)
    .map_err(|e| format!("Mojang's {component} manifest: {e}"))?;
    let files = manifest["files"]
        .as_object()
        .ok_or_else(|| format!("Mojang's {component} manifest lists no files"))?;
    let mut downloads = Vec::new();
    let mut executables = Vec::new();
    let mut links = Vec::new();
    for (name, file) in files {
        let relative = safe_relative(name)?;
        match file.get("type").and_then(Value::as_str) {
            Some("file") => {
                let raw = &file["downloads"]["raw"];
                let path = home.join(&relative);
                let in_bin =
                    relative.starts_with("bin") || relative.to_string_lossy().contains("/bin/");
                if file.get("executable").and_then(Value::as_bool) == Some(true) || in_bin {
                    executables.push(path.clone());
                }
                downloads.push(FileSpec {
                    url: text(raw, "url")?,
                    sha1: text(raw, "sha1")?,
                    size: raw.get("size").and_then(Value::as_u64),
                    path,
                });
            }
            Some("link") => {
                let target = text(file, "target")?;
                links.push((home.join(relative), target));
            }
            _ => {}
        }
    }
    println!(
        "Downloading Mojang's Java {component} ({} files)",
        downloads.len()
    );
    let _ = std::io::stdout().flush();
    download_all(&agent, &downloads, "Java runtime")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in &executables {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o755));
        }
        for (path, target) in &links {
            if !link_stays_inside(&home, path, target) {
                return Err(format!(
                    "unsafe link {target:?} in Mojang's {component} manifest"
                ));
            }
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::remove_file(path);
            std::os::unix::fs::symlink(target, path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (executables, links);
    if let Some(parent) = marker.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(&marker, b"ready").map_err(|e| format!("{}: {e}", marker.display()))?;
    for candidate in &candidates {
        let java = candidate.join("bin").join(java_name);
        if java.is_file()
            && java_major_of(&java).is_some_and(|found| i64::from(found) >= lock.java_major)
        {
            return Ok(Some(candidate.clone()));
        }
    }
    Err(format!(
        "Mojang's {component} runtime did not provide a working Java {} in {}",
        lock.java_major,
        home.display()
    ))
}

fn link_stays_inside(home: &Path, link: &Path, target: &str) -> bool {
    let mut depth = link
        .strip_prefix(home)
        .unwrap_or(link)
        .components()
        .count()
        .saturating_sub(1);
    for component in Path::new(target).components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return false,
        }
    }
    true
}

fn run_prepare(
    prepare: &Path,
    root: &Path,
    cache: &Path,
    lock: &Lock,
    output: &Path,
    java_home: Option<&Path>,
) -> Result<(), String> {
    let server_jar = cache
        .join("versions")
        .join(&lock.version)
        .join(format!("{}-server.jar", lock.version));
    let mut command = Command::new(prepare);
    command
        .arg("--prepare")
        .arg("--root")
        .arg(root)
        .arg("--minecraft-dir")
        .arg(cache)
        .arg("--server-jar")
        .arg(&server_jar)
        .arg("--output")
        .arg(output)
        .stdin(Stdio::null());
    if let Some(home) = java_home {
        command.arg("--java-home").arg(home);
    }
    println!("Preparing the server game files with horizon-prepare…");
    let _ = std::io::stdout().flush();
    let status = command
        .status()
        .map_err(|e| format!("{}: {e}", prepare.display()))?;
    if !status.success() {
        return Err(format!(
            "horizon-prepare failed ({status}) while preparing the server game files"
        ));
    }
    Ok(())
}

fn swap_in(staging: &Path, dest: &Path) -> Result<(), String> {
    let parent = dest
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", dest.display()))?;
    let name = dest.file_name().map_or_else(
        || "resources".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let old = parent.join(format!(".{name}.previous-{}", std::process::id()));
    remove_path(&old);
    let had_old = dest.symlink_metadata().is_ok();
    if had_old {
        fs::rename(dest, &old).map_err(|e| {
            format!(
                "{}: {e}; the previous game files are untouched",
                dest.display()
            )
        })?;
    }
    if let Err(error) = fs::rename(staging, dest) {
        if had_old && let Err(restore) = fs::rename(&old, dest) {
            return Err(format!(
                "{}: {error}; restoring the previous game files from {} also failed: {restore}",
                dest.display(),
                old.display()
            ));
        }
        return Err(format!("{}: {error}", dest.display()));
    }
    if had_old {
        remove_path(&old);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("horizon-auto-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn native_links_must_stay_inside_the_runtime_home() {
        let home = Path::new("/rt");
        assert!(link_stays_inside(home, &home.join("bin/java"), "../lib/x"));
        assert!(!link_stays_inside(
            home,
            &home.join("bin/java"),
            "../../etc/passwd"
        ));
        assert!(!link_stays_inside(home, &home.join("a"), "/etc/passwd"));
    }

    #[test]
    fn paths_and_checksums_are_checked() {
        assert!(safe_relative("a/b.txt").is_ok());
        assert!(safe_relative("../x").is_err());
        assert!(safe_relative("/abs").is_err());
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }

    #[test]
    fn ensure_noops_when_resources_are_already_prepared() {
        let dir = scratch("ready");
        fs::write(dir.join("engine"), b"engine").unwrap();
        let mut config = Config::default();
        config.engine.path = "engine".into();
        fs::write(
            dir.join("server.toml"),
            horizon_server_launch::config::render(&config),
        )
        .unwrap();
        let resources = dir.join("resources");
        fs::create_dir_all(&resources).unwrap();
        for file in [
            "facts.json",
            "block-tags.json",
            "registries.json",
            "commands.json",
        ] {
            fs::write(resources.join(file), b"{}").unwrap();
        }
        fs::create_dir_all(resources.join("assets/minecraft/font")).unwrap();
        fs::create_dir_all(resources.join("assets/minecraft/textures")).unwrap();
        fs::write(resources.join("assets/minecraft/font/default.json"), b"{}").unwrap();
        fs::write(resources.join("assets/minecraft/textures/block.png"), b"x").unwrap();
        fs::write(
            resources.join("horizon-resources.json"),
            format!(
                "{{\"schema\": 1, \"minecraft\": \"{}\"}}",
                launch::GAME_VERSION
            ),
        )
        .unwrap();
        ensure(&dir).unwrap();
        assert!(!dir.join(".horizon/minecraft").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn swap_in_replaces_old_files_and_keeps_them_on_failure() {
        let root = scratch("swap");
        let staging = root.join("staging");
        let destination = root.join("resources");
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("new"), b"new").unwrap();
        fs::create_dir_all(&destination).unwrap();
        fs::write(destination.join("old"), b"old").unwrap();
        swap_in(&staging, &destination).unwrap();
        assert_eq!(fs::read(destination.join("new")).unwrap(), b"new");
        assert!(!destination.join("old").exists());
        assert!(!staging.exists());
        let missing = root.join("missing");
        assert!(swap_in(&missing, &destination).is_err());
        assert_eq!(fs::read(destination.join("new")).unwrap(), b"new");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn facts_manifest_entries_are_checked_and_selected_by_version() {
        let good = br#"{
            "schema": 1,
            "versions": {
                "26.4.1": {
                    "url": "https://example.test/facts.zip",
                    "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                    "sha1": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                    "size": 12,
                    "manifest_sha1": "cccccccccccccccccccccccccccccccccccccccc",
                    "client_sha1": "dddddddddddddddddddddddddddddddddddddddd"
                }
            }
        }"#;
        let entry = parse_facts_manifest(good, "26.4.1").unwrap().unwrap();
        assert_eq!(entry.url, "https://example.test/facts.zip");
        assert_eq!(entry.size, Some(12));
        assert!(parse_facts_manifest(good, "99.0").unwrap().is_none());
        let bad = br#"{"schema": 1, "versions": {"26.4.1": {
            "url": "u", "sha256": "short", "sha1": "b", "manifest_sha1": "c", "client_sha1": "d"
        }}}"#;
        assert!(parse_facts_manifest(bad, "26.4.1").is_err());
    }

    #[test]
    fn setup_resources_go_beside_the_server_binary() {
        let root = scratch("place");
        let server_dir = root.join("server");
        let program = root.join("bin/horizon-client");
        let destination =
            destination_for(&Config::default(), &server_dir, &program, "26.4.1").unwrap();
        assert_eq!(destination, root.join("bin/.local/horizon-client/26.4.1"));
        let mut configured = Config::default();
        configured.engine.resources = "custom/resources".into();
        assert_eq!(
            destination_for(&configured, &server_dir, &program, "26.4.1").unwrap(),
            server_dir.join("custom/resources")
        );
        fs::create_dir_all(server_dir.join("resources")).unwrap();
        fs::write(server_dir.join("resources/horizon-resources.json"), b"{}").unwrap();
        assert_eq!(
            destination_for(&Config::default(), &server_dir, &program, "26.4.1").unwrap(),
            server_dir.join("resources")
        );
        let _ = fs::remove_dir_all(&root);
    }

    fn serve(
        body: &'static [u8],
    ) -> (
        String,
        Arc<AtomicBool>,
        Arc<AtomicUsize>,
        std::thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let count = Arc::new(AtomicUsize::new(0));
        let (stop_flag, counter) = (stop.clone(), count.clone());
        let handle = std::thread::spawn(move || {
            while !stop_flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut request = Vec::new();
                        let mut buffer = [0u8; 1024];
                        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                            match stream.read(&mut buffer) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => request.extend_from_slice(&buffer[..n]),
                            }
                        }
                        counter.fetch_add(1, Ordering::SeqCst);
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        (format!("http://{address}/file"), stop, count, handle)
    }

    #[test]
    fn downloader_checks_checksums_and_reuses_complete_files() {
        let dir = scratch("download");
        let (url, stop, count, handle) = serve(b"hello");
        let spec = FileSpec {
            url: url.clone(),
            sha1: sha1_hex(b"hello"),
            size: Some(5),
            path: dir.join("file"),
        };
        let client = agent();
        download_file(&client, &spec).unwrap();
        assert_eq!(fs::read(&spec.path).unwrap(), b"hello");
        assert_eq!(count.load(Ordering::SeqCst), 1);
        download_file(&client, &spec).unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 1);

        let wrong = FileSpec {
            url,
            sha1: sha1_hex(b"other"),
            size: Some(5),
            path: dir.join("wrong"),
        };
        let error = download_file(&client, &wrong).unwrap_err();
        assert!(error.contains("checksum"), "{error}");
        assert!(!wrong.path.exists());
        stop.store(true, Ordering::SeqCst);
        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
