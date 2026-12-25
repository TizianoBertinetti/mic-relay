//! Canal de control de Mic Relay (sin interfaz): la PC maneja la app del teléfono.
//! Protocolo JSON UTF-8 por líneas sobre TCP autenticado (`MRA3`).

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::auth::SecureSocket;
use crate::net_common::{Emit, EngineEvent, TcpChannelServer, AUTH_FAIL};
use crate::phone_app::PhoneApk;

pub const DEFAULT_CONTROL_PORT: u16 = 5009;
pub const MAX_LINE: usize = 64 * 1024;
/// Un teléfono que deja de leer corta la conexión pasado este tiempo.
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// Órdenes que pueden esperar su turno: la interfaz encola y nunca escribe en el socket.
const OUTBOX_SIZE: usize = 64;
/// Descanso entre ajustes seguidos: arrastrar un control no le manda al teléfono más de unos 30 por segundo.
const ADJUST_PACE: Duration = Duration::from_millis(30);

/// Una orden en espera. La de un ajuste se puede reemplazar por otra más nueva mientras no salió.
struct Order {
    line: Mutex<Option<Vec<u8>>>,
    adjust: bool,
}

impl Order {
    fn new(line: Vec<u8>, adjust: bool) -> Arc<Self> {
        Arc::new(Self {
            line: Mutex::new(Some(line)),
            adjust,
        })
    }

    /// Cambia lo que espera; si ya salió, devuelve la línea para encolarla.
    fn replace(&self, line: Vec<u8>) -> Result<(), Vec<u8>> {
        match self.line.lock().unwrap().as_mut() {
            Some(waiting) => {
                *waiting = line;
                Ok(())
            }
            None => Err(line),
        }
    }
}

struct Inner {
    state: String,
    peer: String,
    hello: Value,
    phone_state: Value,
    conn: Option<Arc<SecureSocket>>,
    outbox: Option<SyncSender<Arc<Order>>>,
    /// El último ajuste encolado, si después no se mandó otra cosa.
    last_adjust: Option<Arc<Order>>,
    /// APK que se ofreció en esta sesión: solo entonces se atienden los pedidos del teléfono.
    update: Option<PhoneApk>,
    stop: Arc<AtomicBool>,
    emit: Emit,
}

impl Inner {
    fn disconnected(&mut self) {
        self.conn = None;
        self.outbox = None;
        self.last_adjust = None;
        self.update = None;
        self.peer.clear();
        self.hello = Value::Null;
        self.phone_state = Value::Null;
    }

    fn set_state(&mut self, state: &str, detail: &str) {
        self.state = state.to_string();
        (self.emit)(EngineEvent::ControlState {
            state: state.to_string(),
            detail: detail.to_string(),
        });
    }
}

pub struct ControlServer {
    inner: Arc<Mutex<Inner>>,
    listener: Mutex<Option<TcpChannelServer>>,
}

impl ControlServer {
    pub fn new(emit: Emit) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                state: "stopped".to_string(),
                peer: String::new(),
                hello: Value::Null,
                phone_state: Value::Null,
                conn: None,
                outbox: None,
                last_adjust: None,
                update: None,
                stop: Arc::new(AtomicBool::new(false)),
                emit,
            })),
            listener: Mutex::new(None),
        }
    }

    pub fn state(&self) -> String {
        self.inner.lock().map(|g| g.state.clone()).unwrap_or_default()
    }

    pub fn peer(&self) -> String {
        self.inner.lock().map(|g| g.peer.clone()).unwrap_or_default()
    }

    pub fn hello(&self) -> Value {
        self.inner
            .lock()
            .map(|g| g.hello.clone())
            .unwrap_or(Value::Null)
    }

    #[cfg(test)]
    pub fn phone_state(&self) -> Value {
        self.inner
            .lock()
            .map(|g| g.phone_state.clone())
            .unwrap_or(Value::Null)
    }

    pub fn start(&self, port: u16) -> io::Result<u16> {
        let mut guard = self.listener.lock().unwrap();
        if let Some(srv) = guard.as_ref() {
            return Ok(srv.local_port);
        }

        let stop_flag = {
            let inn = self.inner.lock().unwrap();
            inn.stop.store(false, Ordering::SeqCst);
            inn.stop.clone()
        };

        let inner_ok = self.inner.clone();
        let inner_fail = self.inner.clone();

        let srv = TcpChannelServer::bind_and_start(
            port,
            "ctl",
            move |conn, addr| {
                Self::start_session(&inner_ok, conn, addr);
            },
            move |peer| {
                let emit = inner_fail.lock().unwrap().emit.clone();
                emit(EngineEvent::Log {
                    level: "warn".to_string(),
                    text: format!("Control: {peer}: {AUTH_FAIL}"),
                });
            },
        )?;
        let actual_port = srv.local_port;
        *guard = Some(srv);
        drop(guard);

        let _ = stop_flag;
        self.inner.lock().unwrap().set_state("listening", "");
        Ok(actual_port)
    }

    pub fn stop(&self) {
        let srv = self.listener.lock().unwrap().take();
        if srv.is_none() {
            return;
        }
        let prev_conn = {
            let mut inn = self.inner.lock().unwrap();
            inn.stop.store(true, Ordering::SeqCst);
            inn.outbox = None;
            inn.last_adjust = None;
            inn.conn.take()
        };
        if let Some(c) = prev_conn {
            c.shutdown();
        }
        drop(srv);
        let mut inn = self.inner.lock().unwrap();
        inn.peer.clear();
        inn.hello = Value::Null;
        inn.phone_state = Value::Null;
        inn.set_state("stopped", "");
    }

    /// Echa al teléfono. El estado se limpia acá: en Windows, cerrar el socket no despierta enseguida a `read_loop`.
    pub fn drop_sessions(&self) {
        let mut inn = self.inner.lock().unwrap();
        if let Some(c) = inn.conn.take() {
            c.shutdown();
            inn.disconnected();
            inn.set_state("listening", "");
        }
    }

    /// Ofrece actualizar la app; después el teléfono pide los pedazos de a uno.
    pub fn offer_update(&self, apk: PhoneApk) -> bool {
        let offer = apk.offer();
        self.inner.lock().unwrap().update = Some(apk);
        self.send(&offer)
    }

    /// Encola una orden para el teléfono; `false` si no hay conexión o dejó de leer.
    pub fn send(&self, message: &Value) -> bool {
        self.enqueue(message, false)
    }

    /// Como `send`, para ajustes que se mandan enteros: si el anterior todavía no salió, este lo reemplaza.
    /// Así arrastrar un control no llena la cola.
    pub fn send_adjust(&self, message: &Value) -> bool {
        self.enqueue(message, true)
    }

    fn enqueue(&self, message: &Value, adjust: bool) -> bool {
        let Ok(mut line) = serde_json::to_vec(message) else {
            return false;
        };
        line.push(b'\n');
        let mut inn = self.inner.lock().unwrap();
        let (Some(conn), Some(outbox)) = (inn.conn.clone(), inn.outbox.clone()) else {
            return false;
        };
        // Otra orden en el medio corta el reemplazo: el orden en que se pidieron se respeta
        let previous = inn.last_adjust.take().filter(|_| adjust);
        if let Some(previous) = previous {
            match previous.replace(line) {
                Ok(()) => {
                    inn.last_adjust = Some(previous);
                    return true;
                }
                Err(back) => line = back,
            }
        }
        let order = Order::new(line, adjust);
        if outbox.try_send(order.clone()).is_err() {
            conn.shutdown();
            return false;
        }
        inn.last_adjust = adjust.then_some(order);
        true
    }

    fn start_session(inner: &Arc<Mutex<Inner>>, conn: Arc<SecureSocket>, addr: SocketAddr) {
        let _ = conn.set_write_timeout(Some(SEND_TIMEOUT));
        let stop_flag = {
            let mut inn = inner.lock().unwrap();
            if inn.stop.load(Ordering::SeqCst) {
                conn.shutdown();
                return;
            }
            if let Some(prev) = inn.conn.take() {
                prev.shutdown();
            }
            inn.conn = Some(conn.clone());
            let (outbox, queued) = mpsc::sync_channel::<Arc<Order>>(OUTBOX_SIZE);
            inn.outbox = Some(outbox);
            inn.last_adjust = None;
            inn.update = None;
            let writer = conn.clone();
            let _ = thread::Builder::new()
                .name("ctl-writer".to_string())
                .spawn(move || {
                    for order in queued {
                        let line = order.line.lock().unwrap().take();
                        if line.is_some_and(|line| writer.send_all(&line).is_err()) {
                            writer.shutdown();
                            break;
                        }
                        if order.adjust {
                            thread::sleep(ADJUST_PACE);
                        }
                    }
                });
            inn.stop.clone()
        };

        let inner_c = inner.clone();
        let peer = addr.ip().to_string();
        let _ = thread::Builder::new()
            .name("ctl-session".to_string())
            .spawn(move || {
                Self::read_loop(inner_c, conn, peer, stop_flag);
            });
    }

    fn read_loop(
        inner: Arc<Mutex<Inner>>,
        conn: Arc<SecureSocket>,
        peer: String,
        stop_flag: Arc<AtomicBool>,
    ) {
        let _ = conn.set_read_timeout(Some(Duration::from_secs(20)));
        let mut buffer = Vec::<u8>::new();
        let mut chunk = [0u8; 4096];

        while !stop_flag.load(Ordering::SeqCst) {
            let n = match conn.recv(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => break,
            };
            buffer.extend_from_slice(&chunk[..n]);
            if buffer.len() > MAX_LINE && !buffer.contains(&b'\n') {
                break;
            }
            while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=pos).collect();
                let line_trimmed = std::str::from_utf8(&line).unwrap_or("").trim();
                if line_trimmed.is_empty() {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<Value>(line_trimmed) else {
                    conn.shutdown();
                    buffer.clear();
                    break;
                };
                let active = inner.lock().unwrap().conn.as_ref().is_some_and(|c| Arc::ptr_eq(c, &conn));
                if active {
                    Self::handle(&inner, &msg, &peer);
                }
            }
        }

        conn.shutdown();
        let mut inn = inner.lock().unwrap();
        let was_active = inn
            .conn
            .as_ref()
            .is_some_and(|c| Arc::ptr_eq(c, &conn));
        if was_active {
            inn.disconnected();
            if !stop_flag.load(Ordering::SeqCst) {
                inn.set_state("listening", "");
                let emit = inn.emit.clone();
                drop(inn);
                emit(EngineEvent::Log {
                    level: "warn".to_string(),
                    text: format!("Control: {peer} desconectado"),
                });
            }
        }
    }

    fn handle(inner: &Arc<Mutex<Inner>>, msg: &Value, peer: &str) {
        let evt = msg.get("evt").and_then(|v| v.as_str()).unwrap_or("");
        match evt {
            "hello" => {
                let name = msg
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("teléfono")
                    .to_string();
                let emit = {
                    let mut inn = inner.lock().unwrap();
                    inn.peer = peer.to_string();
                    inn.hello = msg.clone();
                    inn.set_state("connected", peer);
                    inn.emit.clone()
                };
                emit(EngineEvent::Log {
                    level: "ok".to_string(),
                    text: format!("Control: {peer} conectado ({name})"),
                });
                emit(EngineEvent::ControlHello(msg.clone()));
            }
            "mics" => {
                let emit = {
                    let mut inn = inner.lock().unwrap();
                    if !inn.hello.is_object() {
                        return;
                    }
                    inn.hello["mics"] = msg["mics"].clone();
                    inn.emit.clone()
                };
                emit(EngineEvent::ControlMics(msg["mics"].clone()));
            }
            "state" => {
                let emit = {
                    let mut inn = inner.lock().unwrap();
                    inn.phone_state = msg.clone();
                    inn.emit.clone()
                };
                emit(EngineEvent::ControlPhoneState(msg.clone()));
            }
            "result" => {
                let ok = msg.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                let text = msg
                    .get("msg")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let emit = inner.lock().unwrap().emit.clone();
                emit(EngineEvent::ControlResult { ok, msg: text });
            }
            "update_get" => {
                let offset = msg.get("offset").and_then(|v| v.as_u64()).unwrap_or(u64::MAX);
                let inn = inner.lock().unwrap();
                let (Some(apk), Some(outbox)) = (inn.update.clone(), inn.outbox.clone()) else {
                    return;
                };
                let emit = inn.emit.clone();
                drop(inn);
                let Some(chunk) = apk.chunk(offset) else {
                    return;
                };
                let _ = outbox.try_send(Order::new(format!("{chunk}\n").into_bytes(), false));
                emit(EngineEvent::UpdateSent {
                    sent: offset as usize,
                    total: apk.bytes.len(),
                });
            }
            "update_ready" | "update_error" => {
                let error = (evt == "update_error").then(|| {
                    let text = msg.get("msg").and_then(|v| v.as_str()).unwrap_or("Error desconocido");
                    text.chars().take(200).collect()
                });
                let emit = {
                    let mut inn = inner.lock().unwrap();
                    inn.update = None;
                    inn.emit.clone()
                };
                emit(EngineEvent::UpdateFinished { error });
            }
            _ => {}
        }
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth;
    use serde_json::json;
    use std::net::TcpStream;

    fn wait_until<F: Fn() -> bool>(cond: F) -> bool {
        let start = std::time::Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            if cond() {
                return true;
            }
            thread::sleep(Duration::from_millis(15));
        }
        false
    }

    #[test]
    fn test_send_never_blocks_when_phone_stops_reading() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();
        let srv = ControlServer::new(Arc::new(|_| {}));
        let port = srv.start(0).unwrap();
        let raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let _phone = auth::client_handshake(raw, "ctl", &key).unwrap();

        let big = json!({"cmd": "x", "pad": "a".repeat(512 * 1024)});
        assert!(wait_until(|| srv.send(&json!({"cmd": "get_state"}))));
        let mut rejected = false;
        for _ in 0..1000 {
            let t0 = std::time::Instant::now();
            let ok = srv.send(&big);
            assert!(t0.elapsed() < Duration::from_millis(500));
            if !ok {
                rejected = true;
                break;
            }
        }
        assert!(rejected);
        srv.stop();
    }

    #[test]
    fn arrastrar_un_control_no_corta_y_llega_el_ultimo_valor() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();
        let srv = ControlServer::new(Arc::new(|_| {}));
        let port = srv.start(0).unwrap();
        let raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let phone = auth::client_handshake(raw, "ctl", &key).unwrap();
        assert!(wait_until(|| srv.send(&json!({"cmd": "get_state"}))));
        for zoom in 0..1000 {
            assert!(srv.send_adjust(&json!({"cmd": "camera", "zoom": zoom})), "se cortó en {zoom}");
        }
        assert!(srv.send(&json!({"cmd": "otra"})));
        assert!(srv.send_adjust(&json!({"cmd": "camera", "zoom": 5000})));

        let _ = phone.set_read_timeout(Some(Duration::from_secs(3)));
        let (mut text, mut chunk) = (String::new(), [0u8; 4096]);
        while !text.contains("5000") {
            let n = phone.recv(&mut chunk).expect("sigue conectado");
            assert!(n > 0, "se cortó");
            text.push_str(std::str::from_utf8(&chunk[..n]).unwrap());
        }
        let got: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        let zooms: Vec<i64> = got.iter().filter_map(|m| m["zoom"].as_i64()).collect();
        assert!(zooms.len() < 60 && zooms.is_sorted(), "{zooms:?}");
        // La orden del medio llega después del último valor del arrastre y antes del ajuste siguiente
        let other = got.iter().position(|m| m["cmd"] == "otra").expect("llegó");
        assert_eq!((got[other - 1]["zoom"].as_i64(), got[other + 1]["zoom"].as_i64()), (Some(999), Some(5000)));
        srv.stop();
    }

    #[test]
    fn echar_al_telefono_lo_muestra_desconectado() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();
        let srv = ControlServer::new(Arc::new(|_| {}));
        let port = srv.start(0).unwrap();
        let raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let phone = auth::client_handshake(raw, "ctl", &key).unwrap();
        phone.send_all(b"{\"evt\":\"hello\",\"name\":\"P\"}\n").unwrap();
        assert!(wait_until(|| srv.state() == "connected"));

        srv.drop_sessions();
        assert!(wait_until(|| srv.state() == "listening"));
        assert_eq!((srv.peer(), srv.hello()), (String::new(), Value::Null));
        srv.stop();
    }

    #[test]
    fn test_update_is_served_only_after_the_offer() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();
        let events = Arc::new(Mutex::new(Vec::<EngineEvent>::new()));
        let ev_c = events.clone();
        let srv = ControlServer::new(Arc::new(move |e| ev_c.lock().unwrap().push(e)));
        let port = srv.start(0).unwrap();
        let raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let phone = auth::client_handshake(raw, "ctl", &key).unwrap();
        let read_line = || {
            let (mut line, mut b) = (Vec::new(), [0u8; 1]);
            while b[0] != b'\n' {
                phone.read_exact(&mut b).unwrap();
                line.push(b[0]);
            }
            serde_json::from_slice::<Value>(&line).unwrap()
        };
        // Pedir antes de la oferta no devuelve nada: lo primero que llega es la oferta
        phone.send_all(b"{\"evt\":\"update_get\",\"offset\":0}\n{\"evt\":\"hello\",\"name\":\"P\"}\n").unwrap();
        assert!(wait_until(|| srv.state() == "connected"));

        assert!(srv.offer_update(PhoneApk { bytes: vec![9u8; crate::phone_app::CHUNK + 5].into() }));
        assert_eq!(read_line()["action"], "offer");
        phone.send_all(b"{\"evt\":\"update_get\",\"offset\":32768}\n").unwrap();
        let chunk = read_line();
        assert_eq!((&chunk["action"], &chunk["offset"]), (&json!("data"), &json!(32768)));

        phone.send_all(b"{\"evt\":\"update_ready\"}\n").unwrap();
        assert!(wait_until(|| events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, EngineEvent::UpdateFinished { error: None }))));
        srv.stop();
    }

    #[test]
    fn test_control_server_end_to_end() {
        let _guard = auth::test_global_key_guard();
        let key_str = auth::new_key();
        auth::set_key(&key_str);
        let key = auth::decode_key(&key_str).unwrap();

        let events = Arc::new(Mutex::new(Vec::<EngineEvent>::new()));
        let ev_c = events.clone();
        let srv = ControlServer::new(Arc::new(move |e| {
            ev_c.lock().unwrap().push(e);
        }));

        let port = srv.start(0).unwrap();
        assert_eq!(srv.start(port).unwrap(), port); // idempotent
        assert!(!srv.send(&json!({"cmd": "get_state"})));

        let raw = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let phone = auth::client_handshake(raw, "ctl", &key).unwrap();

        phone
            .send_all(b"{\"evt\":\"hello\",\"name\":\"Pixel\",\"caps\":{},\"mics\":[]}\n")
            .unwrap();
        assert!(wait_until(|| srv.state() == "connected"));
        assert_eq!(srv.hello()["name"], "Pixel");
        assert_eq!(srv.peer(), "127.0.0.1");

        // Split JSON across records
        phone
            .send_all(b"{\"evt\":\"state\",\"mic\":{\"phase\":\"STREAMING\"}}\n{\"evt\":\"res")
            .unwrap();
        phone
            .send_all(b"ult\",\"ok\":false,\"msg\":\"Abr\xc3\xad la app\"}\n\n")
            .unwrap();
        assert!(wait_until(|| {
            events
                .lock()
                .unwrap()
                .iter()
                .any(|e| matches!(e, EngineEvent::ControlResult { .. }))
        }));
        assert_eq!(srv.phone_state()["mic"]["phase"], "STREAMING");

        // Command PC -> phone
        assert!(srv.send(&json!({"cmd": "camera", "action": "set", "height": 1080})));
        let mut line = Vec::new();
        let mut b = [0u8; 1];
        loop {
            phone.read_exact(&mut b).unwrap();
            line.push(b[0]);
            if b[0] == b'\n' {
                break;
            }
        }
        let cmd: Value = serde_json::from_slice(&line).unwrap();
        assert_eq!(cmd["cmd"], "camera");
        assert_eq!(cmd["height"], 1080);

        // Invalid JSON disconnects
        phone.send_all(b"not json\n").unwrap();
        assert!(wait_until(|| srv.state() == "listening"));

        srv.stop();
        assert_eq!(srv.state(), "stopped");
    }
}
