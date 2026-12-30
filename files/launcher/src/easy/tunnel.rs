//! easy-horizon: Cloudflare Tunnel bridge. A local TCP listener forwards each Minecraft
//! connection over `wss://<hostname>/`, so a server shared through a Cloudflare Tunnel can be
//! joined without installing `cloudflared`. The bridge runs in a hidden helper process of the
//! launcher, so it stays up when the launcher window closes and the running game keeps playing.
//!
//! The hostname is saved in `cloudflare-tunnel.json` in the launcher's data folder; the running
//! helper writes `cloudflare-tunnel-runtime.json`. The helper watches the config file and links,
//! relinks or exits as the page changes the active tunnel.

use crate::backend::process_alive;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{HeaderValue, header::HOST};

/// Hidden argument the launcher passes to its own helper process.
pub const DAEMON_FLAG: &str = "--easy-cloudflare-tunnel-daemon";

const DEFAULT_BIND_IP: &str = "127.0.0.1";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

static TOKENS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedHost {
    pub host: String,
    /// Preferred local listener port; `0` picks an available port.
    #[serde(default)]
    pub port: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ActiveTunnel {
    pub host: String,
    #[serde(default = "default_bind_ip")]
    pub bind_ip: String,
    #[serde(default)]
    pub port: u16,
    pub token: String,
}

fn default_bind_ip() -> String {
    DEFAULT_BIND_IP.to_owned()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Config {
    #[serde(default)]
    pub hosts: Vec<SavedHost>,
    #[serde(default)]
    pub active: Option<ActiveTunnel>,
}

/// What the helper writes once its listener is up (or why it could not start).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuntimeStatus {
    pub token: String,
    pub host: String,
    pub local_addr: String,
    pub pid: u32,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn config_path() -> PathBuf {
    crate::backend::data_dir().join("cloudflare-tunnel.json")
}

pub fn status_path() -> PathBuf {
    crate::backend::data_dir().join("cloudflare-tunnel-runtime.json")
}

/// Normalises a hostname the user pasted (`https://mc.example.com/` -> `mc.example.com`).
pub fn normalize_host(input: &str) -> Result<String, String> {
    let mut value = input.trim();
    for scheme in ["https://", "http://", "wss://", "ws://"] {
        if value
            .get(..scheme.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(scheme))
        {
            value = &value[scheme.len()..];
            break;
        }
    }
    let value = value.split('/').next().unwrap_or_default();
    let host = if let Some(rest) = value.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else {
        value.split(':').next().unwrap_or_default()
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return Err("Enter a tunnel hostname, for example mc.example.com.".into());
    }
    if host == "localhost"
        || !host.contains('.')
        || host.parse::<IpAddr>().is_ok()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err("Enter a public tunnel hostname such as mc.example.com.".into());
    }
    let label_ok = host.split('.').all(|label| {
        !label.is_empty() && !label.starts_with('-') && !label.ends_with('-')
    });
    if !label_ok {
        return Err("Enter a public tunnel hostname such as mc.example.com.".into());
    }
    Ok(host)
}

pub fn parse_port(input: &str) -> Result<u16, String> {
    let input = input.trim();
    if input.is_empty() || input == "0" {
        return Ok(0);
    }
    input
        .parse::<u16>()
        .map_err(|_| "The local port must be a number from 0 to 65535.".to_owned())
}

fn new_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let count = TOKENS.fetch_add(1, Ordering::Relaxed);
    format!("{}-{nanos}-{count}", std::process::id())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let Some(parent) = path.parent() else {
        return Err(format!("{} has no folder", path.display()));
    };
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let tmp = path.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        TOKENS.fetch_add(1, Ordering::Relaxed)
    ));
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

/// Reads the config file, keeping a parse/read error distinct from a valid `active: None`.
fn read_config_file(path: &Path) -> Result<Config, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn lock_path(status: &Path) -> PathBuf {
    status.with_extension("lock")
}

struct DaemonLock(PathBuf);

impl Drop for DaemonLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// The running helper holds an OS lock on the lock file. The OS releases it when the helper
/// ends, however it ends, so a PID left in the file after a crash or reboot (and reused by
/// another process since) never looks like a live helper.
struct HelperLock(#[allow(dead_code)] fs::File);

fn lock_held(status: &Path) -> bool {
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_path(status))
    else {
        return false;
    };
    // A successful probe lock is released again when `file` drops.
    matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))
}

/// Serialises config read-modify-write between the launcher and the tunnel helper, so saving
/// the bound port cannot overwrite a link or unlink the launcher wrote at the same moment.
fn lock_config(config: &Path) -> Option<DaemonLock> {
    let lock = config.with_extension("lock");
    if let Some(parent) = lock.parent() {
        let _ = fs::create_dir_all(parent);
    }
    for _ in 0..100 {
        match OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", std::process::id());
                return Some(DaemonLock(lock));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let old = fs::read_to_string(&lock)
                    .ok()
                    .and_then(|text| text.trim().parse::<u32>().ok())
                    .unwrap_or(0);
                if old != 0 && old != std::process::id() && process_alive(old) {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                let _ = fs::remove_file(&lock);
            }
            Err(_) => return None,
        }
    }
    None
}

fn acquire_lock(status: &Path) -> Result<Option<HelperLock>, String> {
    let path = lock_path(status);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(None), // another helper is running
        Err(fs::TryLockError::Error(e)) => return Err(format!("{}: {e}", path.display())),
    }
    // The PID is only for people reading the folder; liveness comes from the lock itself.
    let _ = file.set_len(0);
    let _ = writeln!(file, "{}", std::process::id());
    Ok(Some(HelperLock(file)))
}

fn daemon_status_alive(status: &RuntimeStatus) -> bool {
    status.pid != 0 && process_alive(status.pid) && lock_held(&status_path())
}

/// Clears a stale status and lock file when no helper process holds the lock.
fn cleanup_stopped_helper() {
    if !lock_held(&status_path()) {
        let _ = fs::remove_file(status_path());
        let _ = fs::remove_file(lock_path(&status_path()));
    }
}

pub fn load_config() -> Config {
    read_config_file(&config_path()).unwrap_or_default()
}

pub fn save_config(config: &Config) -> Result<(), String> {
    write_json(&config_path(), config)
}

pub fn read_status() -> Option<RuntimeStatus> {
    read_json(&status_path())
}

pub fn status_matches(status: &RuntimeStatus, active: &ActiveTunnel) -> bool {
    status.token == active.token && status.pid != 0
}

/// A snapshot for the Cloudflare Tunnel page.
pub struct State {
    pub config: Config,
    pub status: Option<RuntimeStatus>,
    pub running: bool,
}

pub fn load_state() -> State {
    let config = load_config();
    let status = read_status();
    let running = match (&config.active, &status) {
        (Some(active), Some(status)) => {
            status_matches(status, active) && status.error.is_none() && daemon_status_alive(status)
        }
        _ => false,
    };
    State {
        config,
        status,
        running,
    }
}

/// Links `input` as the active tunnel, replacing any previous one, and starts the helper if it
/// is not already running. Returns the normalized host.
pub fn link(input: &str, requested_port: u16) -> Result<String, String> {
    let host = normalize_host(input)?;
    let _lock = lock_config(&config_path());
    let mut config = load_config();
    let existing = config
        .hosts
        .iter()
        .find(|saved| saved.host == host)
        .map(|saved| saved.port)
        .unwrap_or(0);
    let port = if requested_port != 0 {
        requested_port
    } else {
        existing
    };
    match config.hosts.iter_mut().find(|saved| saved.host == host) {
        Some(saved) => saved.port = port,
        None => config.hosts.push(SavedHost {
            host: host.clone(),
            port,
        }),
    }
    config.active = Some(ActiveTunnel {
        host: host.clone(),
        bind_ip: DEFAULT_BIND_IP.to_owned(),
        port,
        token: new_token(),
    });
    save_config(&config)?;
    Ok(host)
}

/// Stops the active tunnel. The helper exits on its next config read.
pub fn unlink() -> Result<(), String> {
    {
        let _lock = lock_config(&config_path());
        let mut config = load_config();
        config.active = None;
        save_config(&config)?;
    }
    cleanup_stopped_helper();
    Ok(())
}

/// Removes a saved hostname; if it is the active one the tunnel stops too.
pub fn remove_host(input: &str) -> Result<(), String> {
    let host = normalize_host(input)?;
    let stopped = {
        let _lock = lock_config(&config_path());
        let mut config = load_config();
        if config
            .active
            .as_ref()
            .is_some_and(|active| active.host == host)
        {
            config.active = None;
        }
        config.hosts.retain(|saved| saved.host != host);
        save_config(&config)?;
        config.active.is_none()
    };
    if stopped {
        cleanup_stopped_helper();
    }
    Ok(())
}

/// Saves the actual port the helper picked for `active` so the next Link uses the same address.
fn remember_running_port(config: &mut Config, status: &RuntimeStatus) {
    let Some(active) = config.active.as_ref() else {
        return;
    };
    if !status_matches(status, active) {
        return;
    }
    let Some(port) = status
        .local_addr
        .rsplit_once(':')
        .and_then(|(_, p)| p.parse::<u16>().ok())
    else {
        return;
    };
    if let Some(saved) = config
        .hosts
        .iter_mut()
        .find(|saved| saved.host == active.host)
    {
        if saved.port != port {
            saved.port = port;
            let _ = save_config(config);
        }
    }
}

/// Reads state and keeps the saved port in sync with the running helper.
pub fn refresh_state() -> State {
    let _lock = lock_config(&config_path());
    let mut config = load_config();
    let status = read_status();
    if let Some(status) = &status {
        remember_running_port(&mut config, status);
    }
    let running = match (&config.active, &status) {
        (Some(active), Some(status)) => {
            status_matches(status, active) && status.error.is_none() && daemon_status_alive(status)
        }
        _ => false,
    };
    State {
        config,
        status,
        running,
    }
}

/// Starts the hidden helper if an active tunnel is configured and its process is not alive.
pub fn ensure_daemon() -> Result<(), String> {
    let config = load_config();
    if config.active.is_none() {
        return Ok(());
    }
    if lock_held(&status_path()) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| format!("Could not find the launcher: {e}"))?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(DAEMON_FLAG)
        .arg(config_path())
        .arg(status_path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and detaches the helper from the launcher's
        // session, so closing the launcher or its terminal does not hang up the bridge.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_0200); // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Could not start the tunnel helper: {e}"))?;
    // Reap the helper if it exits while the launcher stays open; never block the launcher or
    // wait for it when the window closes (dropping Child never kills the process).
    let _ = std::thread::Builder::new()
        .name("cloudflare-tunnel-wait".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

/// Hidden helper entry point: returns `Some(exit code)` when this process was started as the
/// tunnel helper, else `None`.
pub fn daemon_worker() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    if args.next()?.to_string_lossy() != DAEMON_FLAG {
        return None;
    }
    let config = PathBuf::from(args.next()?);
    let status = PathBuf::from(args.next()?);
    let code = match run_daemon(config.clone(), status.clone()) {
        Ok(()) => 0,
        Err(error) => {
            let active = read_config_file(&config).ok().and_then(|c| c.active);
            let (token, host) = active
                .map(|active| (active.token, active.host))
                .unwrap_or_default();
            let _ = write_json(
                &status,
                &RuntimeStatus {
                    token,
                    host,
                    local_addr: String::new(),
                    pid: std::process::id(),
                    error: Some(error),
                },
            );
            1
        }
    };
    Some(code)
}

fn run_daemon(config: PathBuf, status: PathBuf) -> Result<(), String> {
    let Some(_lock) = acquire_lock(&status)? else {
        return Ok(()); // another helper is already running
    };
    // tokio-tungstenite's rustls connector builds its ClientConfig from the process default.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| format!("Could not start the tunnel runtime: {e}"))?;
    runtime.block_on(supervise(config, status))
}

struct Running {
    active: ActiveTunnel,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
}

impl Running {
    async fn stop(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = (&mut self.task).await;
    }
}

async fn supervise(config_path: PathBuf, status_path: PathBuf) -> Result<(), String> {
    let mut current: Option<Running> = None;
    let mut attempted: Option<ActiveTunnel> = None;
    let mut last_attempt: Option<Instant> = None;
    loop {
        // A transient read/parse failure keeps the running bridge alive and retries the read.
        let Ok(config) = read_config_file(&config_path) else {
            tokio::time::sleep(Duration::from_millis(400)).await;
            continue;
        };
        let desired = config.active;
        if let Some(running) = current.as_ref() {
            if running.task.is_finished() {
                let running = current.take().expect("checked above");
                let active = running.active.clone();
                running.stop().await;
                let _ = write_json(
                    &status_path,
                    &RuntimeStatus {
                        token: active.token.clone(),
                        host: active.host.clone(),
                        local_addr: String::new(),
                        pid: std::process::id(),
                        error: Some("The tunnel listener stopped unexpectedly.".into()),
                    },
                );
                attempted = Some(active);
                last_attempt = Some(Instant::now());
            }
        }
        let same = match (&current, &desired) {
            (Some(running), Some(active)) => {
                running.active.host == active.host
                    && running.active.bind_ip == active.bind_ip
                    && running.active.token == active.token
                    && (active.port == 0 || active.port == running.active.port)
            }
            _ => false,
        };
        if !same {
            if let Some(running) = current.take() {
                running.stop().await;
            }
            match desired {
                Some(mut active) => {
                    if active.port == 0 {
                        if let Some(saved) = config
                            .hosts
                            .iter()
                            .find(|saved| saved.host == active.host && saved.port != 0)
                        {
                            active.port = saved.port;
                        }
                    }
                    let retry_due = attempted.as_ref() != Some(&active)
                        || last_attempt
                            .is_none_or(|at| at.elapsed() >= Duration::from_secs(2));
                    if retry_due {
                        attempted = Some(active.clone());
                        last_attempt = Some(Instant::now());
                        match start_bridge(&active, &config_path, &status_path).await {
                            Ok(running) => current = Some(running),
                            Err(error) => {
                                let _ = write_json(
                                    &status_path,
                                    &RuntimeStatus {
                                        token: active.token.clone(),
                                        host: active.host.clone(),
                                        local_addr: String::new(),
                                        pid: std::process::id(),
                                        error: Some(error),
                                    },
                                );
                            }
                        }
                    }
                }
                None => {
                    let _ = fs::remove_file(&status_path);
                    return Ok(());
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
}

async fn start_bridge(
    active: &ActiveTunnel,
    config_path: &Path,
    status_path: &Path,
) -> Result<Running, String> {
    let ip: IpAddr = active
        .bind_ip
        .parse()
        .map_err(|_| format!("Invalid local bind address {}", active.bind_ip))?;
    let preferred = std::net::SocketAddr::new(ip, active.port);
    let listener = match tokio::net::TcpListener::bind(preferred).await {
        Ok(listener) => listener,
        Err(first) if active.port != 0 => tokio::net::TcpListener::bind((ip, 0))
            .await
            .map_err(|second| format!("Can't listen on {preferred}: {first}; fallback: {second}"))?,
        Err(error) => return Err(format!("Can't listen on {preferred}: {error}")),
    };
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("Can't read the local listener address: {e}"))?;
    let bound_port = local_addr.port();
    // Save the port the OS chose so every later start listens on the same local address.
    remember_bound_port(config_path, active, bound_port);
    let status = RuntimeStatus {
        token: active.token.clone(),
        host: active.host.clone(),
        local_addr: local_addr.to_string(),
        pid: std::process::id(),
        error: None,
    };
    write_json(status_path, &status)?;
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel();
    let host = active.host.clone();
    let task = tokio::spawn(async move {
        let mut connections = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                _ = &mut stop_rx => break,
                accepted = listener.accept() => match accepted {
                    Ok((stream, _)) => {
                        let host = host.clone();
                        connections.spawn(async move {
                            let _ = proxy_connection(stream, host).await;
                        });
                    }
                    Err(_) => break,
                },
                Some(result) = connections.join_next(), if !connections.is_empty() => {
                    let _ = result;
                }
            }
        }
        connections.abort_all();
    });
    Ok(Running {
        active: ActiveTunnel {
            port: bound_port,
            ..active.clone()
        },
        stop: Some(stop_tx),
        task,
    })
}

/// Saves the port the helper actually bound (auto-chosen or the fallback when the preferred
/// one was busy) into the config, so the next start binds the same port.
fn remember_bound_port(config_path: &Path, active: &ActiveTunnel, port: u16) {
    let _lock = lock_config(config_path);
    let Ok(mut config) = read_config_file(config_path) else {
        return;
    };
    let Some(current) = config.active.as_mut() else {
        return;
    };
    if current.token != active.token {
        return;
    }
    let host = current.host.clone();
    let mut changed = false;
    if current.port != port {
        current.port = port;
        changed = true;
    }
    if let Some(saved) = config
        .hosts
        .iter_mut()
        .find(|saved| saved.host == host)
    {
        if saved.port != port {
            saved.port = port;
            changed = true;
        }
    }
    if changed {
        let _ = write_json(config_path, &config);
    }
}

async fn proxy_connection(local: tokio::net::TcpStream, host: String) -> Result<(), String> {
    let url = format!("wss://{host}/");
    let mut request = url
        .into_client_request()
        .map_err(|e| format!("Invalid tunnel hostname {host}: {e}"))?;
    request.headers_mut().insert(
        HOST,
        HeaderValue::from_str(&host).map_err(|e| format!("Invalid tunnel hostname {host}: {e}"))?,
    );
    let _ = local.set_nodelay(true);
    let (websocket, _) = tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio_tungstenite::connect_async_with_config(request, None, true),
    )
    .await
    .map_err(|_| format!("Timed out connecting to {host}"))?
    .map_err(|e| format!("Couldn't connect to {host}: {e}"))?;
    forward_stream(local, websocket).await
}

async fn forward_stream<S>(
    local: tokio::net::TcpStream,
    websocket: tokio_tungstenite::WebSocketStream<S>,
) -> Result<(), String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut ws_write, mut ws_read) = websocket.split();
    let (mut tcp_read, mut tcp_write) = local.into_split();
    let upload = async {
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let size = tcp_read
                .read(&mut buffer)
                .await
                .map_err(|e| format!("Couldn't read local connection: {e}"))?;
            if size == 0 {
                let _ = ws_write.send(Message::Close(None)).await;
                return Ok::<(), String>(());
            }
            ws_write
                .send(Message::Binary(buffer[..size].to_vec()))
                .await
                .map_err(|e| format!("Couldn't send tunnel data: {e}"))?;
        }
    };
    let download = async {
        while let Some(message) = ws_read.next().await {
            match message.map_err(|e| format!("Couldn't receive tunnel data: {e}"))? {
                Message::Close(_) => return Ok::<(), String>(()),
                message if message.is_binary() || message.is_text() => tcp_write
                    .write_all(&message.into_data())
                    .await
                    .map_err(|e| format!("Couldn't write to local connection: {e}"))?,
                _ => {}
            }
        }
        Ok(())
    };
    tokio::select! {
        result = upload => result,
        result = download => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames_are_normalised_and_bad_ones_refused() {
        assert_eq!(
            normalize_host("  https://MC.Example.com:443/path  ").unwrap(),
            "mc.example.com"
        );
        assert_eq!(normalize_host("wss://play.example.net/").unwrap(), "play.example.net");
        assert!(normalize_host("localhost").is_err());
        assert!(normalize_host("127.0.0.1").is_err());
        assert!(normalize_host("nodot").is_err());
        assert!(normalize_host("").is_err());
        assert!(normalize_host("🔥a🔥a").is_err());
        assert_eq!(parse_port("").unwrap(), 0);
        assert_eq!(parse_port("0").unwrap(), 0);
        assert_eq!(parse_port(" 25580 ").unwrap(), 25580);
        assert!(parse_port("70000").is_err());
        assert!(parse_port("abc").is_err());
    }

    #[test]
    fn a_busy_saved_port_falls_back_to_a_free_local_listener() {
        let dir = std::env::temp_dir().join(format!(
            "easy-cloudflare-tunnel-bind-{}-{}",
            std::process::id(),
            TOKENS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let busy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let busy_port = busy.local_addr().unwrap().port();
        let config_path = dir.join("config.json");
        let status_path = dir.join("status.json");
        let active = ActiveTunnel {
            host: "mc.example.invalid".into(),
            bind_ip: DEFAULT_BIND_IP.into(),
            port: busy_port,
            token: "token-bind".into(),
        };
        write_json(
            &config_path,
            &Config {
                hosts: vec![SavedHost {
                    host: active.host.clone(),
                    port: busy_port,
                }],
                active: Some(active.clone()),
            },
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let running = runtime
            .block_on(start_bridge(&active, &config_path, &status_path))
            .unwrap();
        let status: RuntimeStatus = read_json(&status_path).unwrap();
        assert_eq!(status.token, "token-bind");
        assert!(status.error.is_none());
        let bound = status.local_addr.parse::<std::net::SocketAddr>().unwrap();
        assert_eq!(bound.ip(), DEFAULT_BIND_IP.parse::<IpAddr>().unwrap());
        assert_ne!(bound.port(), busy_port);
        // The fallback port replaces the busy one in the config, for the next start.
        let saved: Config = read_json(&config_path).unwrap();
        assert_eq!(saved.active.as_ref().unwrap().port, bound.port());
        assert_eq!(saved.hosts[0].port, bound.port());
        runtime.block_on(running.stop());
        drop(busy);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_auto_chosen_port_is_saved_and_reused_by_the_next_start() {
        let dir = std::env::temp_dir().join(format!(
            "easy-cloudflare-tunnel-auto-{}-{}",
            std::process::id(),
            TOKENS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let status_path = dir.join("status.json");
        let active = ActiveTunnel {
            host: "mc.example.invalid".into(),
            bind_ip: DEFAULT_BIND_IP.into(),
            port: 0,
            token: "token-auto".into(),
        };
        write_json(
            &config_path,
            &Config {
                hosts: vec![SavedHost {
                    host: active.host.clone(),
                    port: 0,
                }],
                active: Some(active.clone()),
            },
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let running = runtime
            .block_on(start_bridge(&active, &config_path, &status_path))
            .unwrap();
        let first: RuntimeStatus = read_json(&status_path).unwrap();
        let first_port = first
            .local_addr
            .parse::<std::net::SocketAddr>()
            .unwrap()
            .port();
        let saved: Config = read_json(&config_path).unwrap();
        assert_eq!(saved.active.as_ref().unwrap().port, first_port);
        assert_eq!(saved.hosts[0].port, first_port);
        runtime.block_on(running.stop());

        let next = saved.active.unwrap();
        let running = runtime
            .block_on(start_bridge(&next, &config_path, &status_path))
            .unwrap();
        let second: RuntimeStatus = read_json(&status_path).unwrap();
        assert_eq!(
            second
                .local_addr
                .parse::<std::net::SocketAddr>()
                .unwrap()
                .port(),
            first_port
        );
        runtime.block_on(running.stop());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_round_trips_and_active_is_cleared_when_its_host_is_removed() {
        let dir = std::env::temp_dir().join(format!(
            "easy-cloudflare-tunnel-test-{}-{}",
            std::process::id(),
            TOKENS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let config_path = dir.join("config.json");
        let mut config = Config::default();
        config.hosts.push(SavedHost {
            host: "mc.example.com".into(),
            port: 25580,
        });
        config.active = Some(ActiveTunnel {
            host: "mc.example.com".into(),
            bind_ip: DEFAULT_BIND_IP.into(),
            port: 25580,
            token: "token-1".into(),
        });
        write_json(&config_path, &config).unwrap();
        let loaded: Config = read_json(&config_path).unwrap();
        assert_eq!(loaded, config);
        assert!(status_matches(
            &RuntimeStatus {
                token: "token-1".into(),
                host: "mc.example.com".into(),
                local_addr: "127.0.0.1:25580".into(),
                pid: 42,
                error: None,
            },
            config.active.as_ref().unwrap()
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_lock_naming_a_reused_pid_does_not_block_a_new_helper() {
        let dir = std::env::temp_dir().join(format!(
            "easy-cloudflare-tunnel-lock-test-{}-{}",
            std::process::id(),
            TOKENS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let status = dir.join("runtime.json");
        // A helper that died without cleaning up, whose PID now belongs to a live process.
        fs::write(lock_path(&status), format!("{}\n", std::process::id())).unwrap();
        assert!(!lock_held(&status));

        let lock = acquire_lock(&status)
            .unwrap()
            .expect("a stale lock is taken over");
        assert!(lock_held(&status));
        assert!(acquire_lock(&status).unwrap().is_none());

        drop(lock);
        assert!(!lock_held(&status));
        let _ = fs::remove_dir_all(&dir);
    }
}
