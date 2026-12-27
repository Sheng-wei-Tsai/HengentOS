//! Loopback transport. Only encrypted, fresh extension requests can register
//! a profile. A command is consumed once and its reply is bound to that poll.
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use ring::{
    aead::*,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};
use tauri::Manager;

#[cfg(test)]
const HOST: &str = "127.0.0.1:43880";
#[cfg(not(test))]
const HOST: &str = "127.0.0.1:43879";
pub const BROWSERS: [&str; 6] = ["Chrome", "Edge", "Brave", "Firefox", "Zen", "Safari"];
const TTL: Duration = Duration::from_secs(9);
const LIMIT: usize = 24 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;
fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| "rng")?;
    Ok(bytes)
}
fn cipher(key: &[u8]) -> Result<LessSafeKey> {
    Ok(LessSafeKey::new(
        UnboundKey::new(&AES_256_GCM, key).map_err(|_| "key")?,
    ))
}
fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

struct Pending {
    at: Instant,
    id: String,
    action: Option<Value>,
    done: mpsc::Sender<Result<Value>>,
}
struct Profile {
    last: Instant,
    data: Value,
    pending: Option<Pending>,
}
#[derive(Default)]
pub struct Hub {
    keys: HashMap<String, Vec<u8>>,
    profiles: HashMap<String, Profile>,
    seen: HashMap<[u8; 12], Instant>,
}
type Shared = Arc<Mutex<Hub>>;
static HUB: Mutex<Option<Shared>> = Mutex::new(None);

// Serialize binding with registration, but let the next UI poll retry a failed bind.
fn get_or_start(
    slot: &Mutex<Option<Shared>>,
    start: impl FnOnce() -> Result<Shared>,
) -> Result<Shared> {
    let mut current = slot.lock().unwrap();
    if let Some(hub) = current.as_ref() {
        return Ok(Arc::clone(hub));
    }
    let hub = start()?;
    *current = Some(Arc::clone(&hub));
    Ok(hub)
}

pub fn pairing(base: &Path, browser: &str) -> Result<Value> {
    if !BROWSERS.contains(&browser) {
        return Err("browser");
    }
    let path = base.join(format!("hub-{browser}.key"));
    if !path.exists() {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|_| "write")?;
        file.write_all(&random::<32>()?).map_err(|_| "write")?;
    }
    let meta = path.symlink_metadata().map_err(|_| "key")?;
    if !meta.is_file() || meta.len() != 32 || meta.permissions().mode() & 0o077 != 0 {
        return Err("key");
    }
    let key = fs::read(path).map_err(|_| "key")?;

    Ok(
        json!({"browser":browser,"key":B64.encode(key),"endpoint":format!("http://{HOST}/{browser}")}),
    )
}

pub fn register(cfg: &Value) -> Result<()> {
    if let Some(h) = HUB.lock().unwrap().as_ref() {
        h.lock().unwrap().keys.insert(
            cfg["browser"].as_str().ok_or("browser")?.into(),
            B64.decode(cfg["key"].as_str().ok_or("key")?)
                .map_err(|_| "key")?,
        );
    }
    Ok(())
}
impl Hub {
    fn exchange(&mut self, browser: &str, packet: &mut [u8]) -> Result<Vec<u8>> {
        let key = cipher(self.keys.get(browser).ok_or("unpaired")?)?;
        if packet.len() < 28 {
            return Err("packet");
        }
        let nonce: [u8; 12] = packet[..12].try_into().unwrap();
        let bytes = key
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(b"hub-v1"),
                &mut packet[12..],
            )
            .map_err(|_| "auth")?;
        let body: Value = serde_json::from_slice(bytes).map_err(|_| "json")?;
        self.seen.retain(|_, at| at.elapsed().as_secs() < 65);
        if now().abs_diff(body["at"].as_i64().ok_or("time")?) > 30000
            || self.seen.contains_key(&nonce)
        {
            return Err("stale");
        }
        self.seen.insert(nonce, Instant::now());
        let id = body["profile"]
            .as_str()
            .filter(|s| s.len() == 36 && s.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'))
            .ok_or("profile")?;
        let source = format!("{browser}/{id}");
        let mut reply = json!({});
        if !self.profiles.contains_key(&source) && body["data"].is_null() {
            reply = json!({"refresh":true});
        } else {
            let slot = self.profiles.entry(source).or_insert_with(|| Profile {
                last: Instant::now(),
                data: Value::Null,
                pending: None,
            });
            slot.last = Instant::now();
            if !body["data"].is_null() {
                slot.data = body["data"].clone();
            }
            if let Some(p) = &mut slot.pending {
                if p.at.elapsed() >= TTL {
                    slot.pending = None
                } else if body["ack"] == p.id && p.action.is_none() {
                    let _ = p.done.send(if body["error"].is_string() {
                        Err(match body["error"].as_str() {
                            Some("changed") => "changed",
                            Some("storage") => "storage",
                            Some("partial") => "partial",
                            _ => "failed",
                        })
                    } else {
                        Ok(body["result"].clone())
                    });
                    slot.pending = None;
                } else if let Some(action) = p.action.take() {
                    reply = json!({"id":p.id,"action":action})
                }
            }
        }
        let iv = random::<12>()?;
        let mut out = reply.to_string().into_bytes();
        key.seal_in_place_append_tag(Nonce::assume_unique_for_key(iv), Aad::from(nonce), &mut out)
            .map_err(|_| "encrypt")?;
        Ok([iv.as_slice(), &out].concat())
    }
    fn list(&self) -> Value {
        let mut rows: Vec<_> = self
            .profiles
            .iter()
            .map(|(id, p)| json!({"id":id,"online":p.last.elapsed()<TTL,"data":p.data}))
            .collect();
        rows.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Value::Array(rows)
    }
    fn queue(&mut self, source: &str, action: Value) -> Result<mpsc::Receiver<Result<Value>>> {
        if !matches!(
            action["op"].as_str(),
            Some("focus" | "rename" | "save" | "restore" | "profile" | "auto" | "group")
        ) {
            return Err("action");
        }
        let p = self
            .profiles
            .get_mut(source)
            .filter(|p| p.last.elapsed() < TTL)
            .ok_or("offline")?;
        if p.pending.as_ref().is_some_and(|q| q.at.elapsed() < TTL) {
            return Err("busy");
        }
        let (done, rx) = mpsc::channel();
        p.pending = Some(Pending {
            at: Instant::now(),
            id: B64.encode(random::<16>()?),
            action: Some(action),
            done,
        });
        Ok(rx)
    }
}

fn request(stream: &mut TcpStream, hub: &Shared) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let (browser, start, len) = loop {
        let mut tmp = [0; 8192];
        let n = stream.read(&mut tmp).map_err(|_| "read")?;
        if n == 0 || buf.len() > 16384 {
            return Err("headers");
        }
        buf.extend_from_slice(&tmp[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut req = httparse::Request::new(&mut headers);
        if let httparse::Status::Complete(start) = req.parse(&buf).map_err(|_| "http")? {
            let header = |name: &str| {
                req.headers
                    .iter()
                    .find(|h| h.name.eq_ignore_ascii_case(name))
                    .and_then(|h| std::str::from_utf8(h.value).ok())
            };
            if req.method != Some("POST")
                || header("host") != Some(HOST)
                || header("content-type") != Some("application/octet-stream")
                || header("transfer-encoding").is_some()
            {
                return Err("method");
            }
            let browser = req
                .path
                .and_then(|s| s.strip_prefix('/'))
                .filter(|b| BROWSERS.contains(b))
                .ok_or("browser")?;
            let len = header("content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|v| *v <= LIMIT)
                .ok_or("length")?;
            break (browser.to_owned(), start, len);
        }
    };
    if buf.len() > start + len {
        return Err("extra");
    }
    let read = buf.len();
    buf.resize(start + len, 0);
    stream.read_exact(&mut buf[read..]).map_err(|_| "read")?;
    hub.lock().unwrap().exchange(&browser, &mut buf[start..])
}
pub fn listen(base: &Path) -> Result<Shared> {
    let listener = TcpListener::bind(HOST).map_err(|_| "port")?;
    let mut h = Hub::default();
    for b in BROWSERS {
        if base.join(format!("hub-{b}.key")).exists() {
            let cfg = pairing(base, b)?;
            h.keys.insert(
                b.into(),
                B64.decode(cfg["key"].as_str().unwrap())
                    .map_err(|_| "key")?,
            );
        }
    }
    let shared = Arc::new(Mutex::new(h));
    // A small fixed worker pool bounds memory even for malformed loopback clients.
    let socket = Arc::new(listener);
    for _ in 0..3 {
        let socket = socket.clone();
        let hub = shared.clone();
        std::thread::spawn(move || {
            for mut stream in socket.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
                let (status, body) = match request(&mut stream, &hub) {
                    Ok(data) => ("200 OK", data),
                    Err(_) => ("403 Forbidden", vec![]),
                };
                let _=write!(stream,"HTTP/1.1 {status}\r\nConnection: close\r\nCache-Control: no-store\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",body.len()).and_then(|_|stream.write_all(&body));
            }
        });
    }
    Ok(shared)
}

#[tauri::command]
pub async fn browser_hub(
    window: tauri::WebviewWindow,
    source: Option<String>,
    action: Option<Value>,
) -> Result<Value> {
    if window.label() != "main" || !window.is_visible().unwrap_or(false) {
        return Err("not_visible");
    }
    let base = window.path().app_data_dir().map_err(|_| "folder")?;
    tauri::async_runtime::spawn_blocking(move || {
        let hub = get_or_start(&HUB, || listen(&base))?;
        if let Some(a) = action {
            let rx = hub.lock().unwrap().queue(&source.ok_or("offline")?, a)?;
            rx.recv_timeout(TTL).map_err(|_| "timeout")?
        } else {
            Ok(hub.lock().unwrap().list())
        }
    })
    .await
    .map_err(|_| "launch")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_bind_retries_and_concurrent_polls_share_one_hub() {
        let slot = Mutex::new(None);
        assert_eq!(get_or_start(&slot, || Err("port")).err(), Some("port"));
        let starts = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let polls: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        get_or_start(&slot, || {
                            starts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            Ok(Arc::new(Mutex::new(Hub::default())))
                        })
                        .unwrap()
                    })
                })
                .collect();
            let hub = polls
                .into_iter()
                .map(|p| p.join().unwrap())
                .reduce(|a, b| {
                    assert!(Arc::ptr_eq(&a, &b));
                    a
                })
                .unwrap();
            assert!(Arc::ptr_eq(
                &hub,
                &get_or_start(&slot, || panic!("already started")).unwrap()
            ));
        });
        assert_eq!(starts.into_inner(), 1);
    }

    #[test]
    fn reject_forgery_replay_and_stale_profiles() {
        let mut h = Hub::default();
        h.keys.insert("Chrome".into(), vec![9; 32]);
        let iv = [1; 12];
        let id = "11111111-1111-1111-1111-111111111111";
        let mut body = json!({"at":now(),"profile":id,"data":{"live":[]}})
            .to_string()
            .into_bytes();
        cipher(&[9; 32])
            .unwrap()
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(iv),
                Aad::from(b"hub-v1"),
                &mut body,
            )
            .unwrap();
        let packet = [iv.as_slice(), &body].concat();
        let mut forged = packet.clone();
        forged[14] ^= 1;
        assert_eq!(h.exchange("Chrome", &mut forged).unwrap_err(), "auth");
        assert!(h.profiles.is_empty());
        h.exchange("Chrome", &mut packet.clone()).unwrap();
        assert_eq!(
            h.exchange("Chrome", &mut packet.clone()).unwrap_err(),
            "stale"
        );
        let s = format!("Chrome/{id}");
        assert!(h.queue(&s, json!({"op":"openUrl"})).is_err());
        assert!(
            h.queue(&format!("Edge/{id}"), json!({"op":"save"}))
                .is_err()
        );
        h.profiles.get_mut(&s).unwrap().last -= TTL;
        assert_eq!(h.queue(&s, json!({"op":"save"})).unwrap_err(), "offline");
    }

    // Use a pipe in place of Tauri IPC so the isolated UI never sees a key.
    #[test]
    #[ignore = "requires local Playwright and Chrome for Testing"]
    fn isolated_chrome() {
        use std::{
            io::{BufRead, BufReader},
            process::{Command, Stdio},
        };
        let root =
            std::env::temp_dir().join(format!("browser-hub-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let cfg = pairing(&root, "Chrome").unwrap();
        crate::chrome_library::prepare(&root.join("extension"), &cfg).unwrap();
        let hub = listen(&root).unwrap();
        let mut child = Command::new("node")
            .args(["../../chrome-tab-library/hub-e2e.cjs"])
            .arg(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        for line in BufReader::new(child.stdout.take().unwrap()).lines() {
            let req: Value = serde_json::from_str(&line.unwrap()).unwrap();
            let result = if let Some(source) = req["source"].as_str() {
                let rx = hub.lock().unwrap().queue(source, req["action"].clone());
                rx.and_then(|rx| rx.recv_timeout(TTL).map_err(|_| "timeout")?)
            } else {
                Ok(hub.lock().unwrap().list())
            };
            writeln!(
                child.stdin.as_mut().unwrap(),
                "{}",
                serde_json::to_string(&result).unwrap()
            )
            .unwrap();
        }
        let status = child.wait().unwrap();
        fs::remove_dir_all(root).unwrap();
        assert!(status.success());
    }
}
