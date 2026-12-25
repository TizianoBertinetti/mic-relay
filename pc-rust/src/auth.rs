//! Emparejamiento autenticado y cifrado (`MRA3`): solo el teléfono que escaneó el QR de esta PC
//! puede conectarse, y nadie más en la red puede oír ni ver lo que viaja.
//!
//! 100% compatible con `android/.../Auth.kt`.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

pub const MAGIC: &[u8; 4] = b"MRA3";
pub const CONFIRM: &[u8; 7] = b"MRA3 ok";
pub const NONCE_SIZE: usize = 16;
pub const MAC_SIZE: usize = 32;
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
pub const GCM_TAG_SIZE: usize = 16;
pub const UDP_NONCE_SIZE: usize = 12;
pub const MAX_RECORD: usize = 1 << 20; // 1 MiB
pub const MAX_PENDING_HANDSHAKES: usize = 8;
/// Un teléfono abre hasta 4 canales a la vez; una sola IP no puede ocupar todos los cupos.
pub const MAX_PENDING_PER_IP: usize = 4;
pub const FAIL_LOG_EVERY: Duration = Duration::from_secs(10);

static GLOBAL_KEY: OnceLock<RwLock<Option<[u8; 32]>>> = OnceLock::new();
static PENDING: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
/// Por equipo: cuándo se avisó por última vez y cuántos intentos van desde entonces.
type Fails = HashMap<String, (Option<Instant>, u32)>;
static FAILS_LOG: OnceLock<Mutex<Fails>> = OnceLock::new();

fn global_key_lock() -> &'static RwLock<Option<[u8; 32]>> {
    GLOBAL_KEY.get_or_init(|| RwLock::new(None))
}

fn fails_lock() -> &'static Mutex<Fails> {
    FAILS_LOG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Clave nueva en base64 url-safe sin relleno (43 caracteres).
pub fn new_key() -> String {
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    URL_SAFE_NO_PAD.encode(raw)
}

/// Decodifica una clave base64 url-safe (con o sin `=`). Devuelve `None` si no son exactamente 32 bytes.
pub fn decode_key(text: &str) -> Option<[u8; 32]> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD
        .decode(trimmed.trim_end_matches('='))
        .or_else(|_| URL_SAFE.decode(trimmed))
        .ok()?;
    decoded.try_into().ok()
}

pub fn set_key(text: &str) {
    let parsed = decode_key(text);
    if let Ok(mut guard) = global_key_lock().write() {
        *guard = parsed;
    }
}

pub fn current_key() -> Option<[u8; 32]> {
    global_key_lock().read().ok().and_then(|g| *g)
}

/// Huella pública de la clave (16 hex chars).
pub fn fingerprint(text: &str) -> String {
    let Some(key) = decode_key(text) else {
        return String::new();
    };
    let mut hasher = Sha256::new();
    hasher.update(b"micrelay-id|");
    hasher.update(key);
    let digest = hasher.finalize();
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    hex
}

fn hmac_sha256(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC key is 32 bytes");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

pub fn response(
    key: &[u8; 32],
    who: &str,
    channel: &str,
    nonce_pc: &[u8],
    nonce_phone: &[u8],
) -> [u8; 32] {
    let label = format!("micrelay3|{who}|{channel}|");
    hmac_sha256(key, &[label.as_bytes(), nonce_pc, nonce_phone])
}

pub fn session_key(
    key: &[u8; 32],
    channel: &str,
    sender: &str,
    nonce_pc: &[u8],
    nonce_phone: &[u8],
) -> [u8; 32] {
    let label = format!("micrelay|enc|{channel}|{sender}|");
    hmac_sha256(key, &[label.as_bytes(), nonce_pc, nonce_phone])
}

pub fn udp_key(key: &[u8; 32], nonce_pc: &[u8], nonce_phone: &[u8]) -> [u8; 32] {
    hmac_sha256(key, &[b"micrelay3|enc|mic-udp|", nonce_pc, nonce_phone])
}

#[inline]
fn make_nonce(counter: u64) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[4..12].copy_from_slice(&counter.to_be_bytes());
    nonce
}

#[cfg(test)]
pub fn udp_seal(packet: &[u8], key: &[u8; 32], counter: u64) -> Vec<u8> {
    let cipher = Aes256Gcm::new_from_slice(key).expect("32-byte key");
    let nonce_bytes = make_nonce(counter);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let sealed = cipher.encrypt(nonce, packet).expect("AES-GCM encrypt");
    let mut out = Vec::with_capacity(UDP_NONCE_SIZE + sealed.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&sealed);
    out
}

pub fn udp_open(packet: &[u8], key: &[u8; 32]) -> Option<(u64, Vec<u8>)> {
    if packet.len() <= UDP_NONCE_SIZE + GCM_TAG_SIZE || &packet[..4] != b"\0\0\0\0" {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    let nonce = Nonce::from_slice(&packet[..UDP_NONCE_SIZE]);
    let plain = cipher.decrypt(nonce, &packet[UDP_NONCE_SIZE..]).ok()?;
    let counter = u64::from_be_bytes(packet[4..UDP_NONCE_SIZE].try_into().ok()?);
    Some((counter, plain))
}

/// Ventana deslizante anti-replay.
pub struct ReplayWindow {
    size: usize,
    top: Option<u64>,
    words: Vec<u64>,
}

impl ReplayWindow {
    pub fn new(size: usize) -> Self {
        let size = size.max(1);
        let word_count = size.div_ceil(64);
        Self {
            size,
            top: None,
            words: vec![0u64; word_count],
        }
    }

    pub fn accept(&mut self, counter: u64) -> bool {
        match self.top {
            None => {
                self.top = Some(counter);
                self.words.fill(0);
                self.words[0] = 1;
                true
            }
            Some(top) if counter > top => {
                let shift = counter - top;
                if shift >= self.size as u64 {
                    self.words.fill(0);
                    self.words[0] = 1;
                } else {
                    self.shift_left(shift as usize);
                    self.words[0] |= 1;
                    self.mask_to_size();
                }
                self.top = Some(counter);
                true
            }
            Some(top) => {
                let back = top - counter;
                if back >= self.size as u64 {
                    return false;
                }
                let idx = (back / 64) as usize;
                let bit = (back % 64) as u32;
                let mask = 1u64 << bit;
                if (self.words[idx] & mask) != 0 {
                    return false;
                }
                self.words[idx] |= mask;
                true
            }
        }
    }

    fn shift_left(&mut self, shift: usize) {
        let word_shift = shift / 64;
        let bit_shift = (shift % 64) as u32;
        let n = self.words.len();
        if word_shift >= n {
            self.words.fill(0);
            return;
        }
        for i in (0..n).rev() {
            let mut val = if i >= word_shift {
                self.words[i - word_shift] << bit_shift
            } else {
                0
            };
            if bit_shift != 0 && i > word_shift {
                val |= self.words[i - word_shift - 1] >> (64 - bit_shift);
            }
            self.words[i] = val;
        }
    }

    fn mask_to_size(&mut self) {
        let rem = self.size % 64;
        if rem != 0 {
            if let Some(last) = self.words.last_mut() {
                *last &= (1u64 << rem) - 1;
            }
        }
    }
}

struct SendState {
    sock: TcpStream,
    cipher: Aes256Gcm,
    counter: u64,
    out_buf: Vec<u8>,
}

struct RecvState {
    sock: TcpStream,
    cipher: Aes256Gcm,
    counter: u64,
    raw: Vec<u8>,
    plain: VecDeque<u8>,
    read_buf: Box<[u8; 65536]>,
}

/// Socket TCP con registros cifrados AES-256-GCM y contadores independientes por sentido.
pub struct SecureSocket {
    pub udp_key: [u8; 32],
    sock: TcpStream,
    send: Mutex<SendState>,
    recv: Mutex<RecvState>,
}

impl SecureSocket {
    pub fn new(
        sock: TcpStream,
        send_key: [u8; 32],
        recv_key: [u8; 32],
        udp_key: [u8; 32],
    ) -> io::Result<Self> {
        let send_sock = sock.try_clone()?;
        let recv_sock = sock.try_clone()?;
        Ok(Self {
            udp_key,
            sock,
            send: Mutex::new(SendState {
                sock: send_sock,
                cipher: Aes256Gcm::new_from_slice(&send_key).expect("32-byte key"),
                counter: 0,
                out_buf: Vec::with_capacity(4096),
            }),
            recv: Mutex::new(RecvState {
                sock: recv_sock,
                cipher: Aes256Gcm::new_from_slice(&recv_key).expect("32-byte key"),
                counter: 0,
                raw: Vec::with_capacity(65536),
                plain: VecDeque::with_capacity(65536),
                read_buf: Box::new([0u8; 65536]),
            }),
        })
    }

    pub fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        if let Ok(g) = self.recv.lock() {
            let _ = g.sock.set_read_timeout(dur);
        }
        self.sock.set_read_timeout(dur)
    }

    pub fn set_write_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        if let Ok(g) = self.send.lock() {
            let _ = g.sock.set_write_timeout(dur);
        }
        self.sock.set_write_timeout(dur)
    }

    pub fn set_nodelay(&self, nodelay: bool) -> io::Result<()> {
        self.sock.set_nodelay(nodelay)
    }

    pub fn shutdown(&self) {
        let _ = self.sock.shutdown(Shutdown::Both);
    }

    pub fn send_all(&self, data: &[u8]) -> io::Result<()> {
        let mut st = self
            .send
            .lock()
            .map_err(|_| io::Error::other("send mutex poisoned"))?;
        st.out_buf.clear();
        if data.is_empty() {
            let nonce_bytes = make_nonce(st.counter);
            let sealed = st
                .cipher
                .encrypt(Nonce::from_slice(&nonce_bytes), b"".as_ref())
                .map_err(|_| io::Error::other("encrypt failed"))?;
            st.counter += 1;
            st.out_buf
                .extend_from_slice(&(sealed.len() as u32).to_be_bytes());
            st.out_buf.extend_from_slice(&sealed);
        } else {
            for chunk in data.chunks(MAX_RECORD) {
                let nonce_bytes = make_nonce(st.counter);
                let sealed = st
                    .cipher
                    .encrypt(Nonce::from_slice(&nonce_bytes), chunk)
                    .map_err(|_| io::Error::other("encrypt failed"))?;
                st.counter += 1;
                st.out_buf
                    .extend_from_slice(&(sealed.len() as u32).to_be_bytes());
                st.out_buf.extend_from_slice(&sealed);
            }
        }
        let SendState { sock, out_buf, .. } = &mut *st;
        sock.write_all(out_buf)
    }

    pub fn recv(&self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut st = self
            .recv
            .lock()
            .map_err(|_| io::Error::other("recv mutex poisoned"))?;
        while st.plain.is_empty() {
            if !Self::read_record(&mut st)? {
                return Ok(0);
            }
        }
        let n = buf.len().min(st.plain.len());
        let (s1, s2) = st.plain.as_slices();
        let first = n.min(s1.len());
        buf[..first].copy_from_slice(&s1[..first]);
        if first < n {
            let rem = n - first;
            buf[first..n].copy_from_slice(&s2[..rem]);
        }
        st.plain.drain(..n);
        Ok(n)
    }

    pub fn read_exact(&self, mut buf: &mut [u8]) -> io::Result<()> {
        while !buf.is_empty() {
            let n = self.recv(buf)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "conexión cerrada",
                ));
            }
            buf = &mut buf[n..];
        }
        Ok(())
    }

    fn read_record(st: &mut RecvState) -> io::Result<bool> {
        loop {
            if st.raw.len() >= 4 {
                let length = u32::from_be_bytes(st.raw[..4].try_into().unwrap()) as usize;
                if !(GCM_TAG_SIZE..=MAX_RECORD + GCM_TAG_SIZE).contains(&length) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "registro cifrado inválido",
                    ));
                }
                if st.raw.len() >= 4 + length {
                    let nonce_bytes = make_nonce(st.counter);
                    let plain_res = st
                        .cipher
                        .decrypt(Nonce::from_slice(&nonce_bytes), &st.raw[4..4 + length]);
                    st.raw.drain(..4 + length);
                    let plain = plain_res.map_err(|_| {
                        io::Error::new(io::ErrorKind::InvalidData, "registro cifrado alterado")
                    })?;
                    st.counter += 1;
                    st.plain.extend(&plain);
                    return Ok(true);
                }
            }
            let n = st.sock.read(&mut *st.read_buf)?;
            if n == 0 {
                if !st.raw.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "cerró en medio de un registro cifrado",
                    ));
                }
                return Ok(false);
            }
            st.raw.extend_from_slice(&st.read_buf[..n]);
        }
    }
}

/// Como `read_exact`, pero con un plazo para el total: mandar de a un byte no lo estira.
fn read_exact_before(conn: &mut TcpStream, mut buf: &mut [u8], deadline: Instant) -> io::Result<()> {
    while !buf.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        conn.set_read_timeout(Some(left))?;
        match conn.read(buf) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => buf = &mut buf[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub fn server_handshake(conn: TcpStream, channel: &str) -> Option<Arc<SecureSocket>> {
    let key = current_key()?;
    let session = server_handshake_with_key(conn, channel, &key, HANDSHAKE_TIMEOUT)?;
    // La clave se pudo cambiar en el medio: el celular que se quiso sacar no tiene que quedar adentro
    (current_key() == Some(key)).then_some(session)
}

pub fn server_handshake_with_key(
    mut conn: TcpStream,
    channel: &str,
    key: &[u8; 32],
    timeout: Duration,
) -> Option<Arc<SecureSocket>> {
    let prev_read = conn.read_timeout().ok().flatten();
    let prev_write = conn.write_timeout().ok().flatten();
    let _ = conn.set_read_timeout(Some(timeout));
    let _ = conn.set_write_timeout(Some(timeout));

    let res = (|| -> Option<Arc<SecureSocket>> {
        let mut nonce = [0u8; NONCE_SIZE];
        rand::thread_rng().fill_bytes(&mut nonce);

        let mut challenge = Vec::with_capacity(MAGIC.len() + NONCE_SIZE);
        challenge.extend_from_slice(MAGIC);
        challenge.extend_from_slice(&nonce);
        conn.write_all(&challenge).ok()?;

        let mut answer = [0u8; MAC_SIZE + NONCE_SIZE];
        read_exact_before(&mut conn, &mut answer, Instant::now() + timeout).ok()?;
        let (mac_phone, phone_nonce) = answer.split_at(MAC_SIZE);

        let expected_phone = response(key, "phone", channel, &nonce, phone_nonce);
        if mac_phone.ct_eq(&expected_phone).unwrap_u8() != 1 {
            return None;
        }

        let pc_mac = response(key, "pc", channel, &nonce, phone_nonce);
        conn.write_all(&pc_mac).ok()?;

        let _ = conn.set_read_timeout(prev_read);
        let _ = conn.set_write_timeout(prev_write);

        let send_k = session_key(key, channel, "pc", &nonce, phone_nonce);
        let recv_k = session_key(key, channel, "phone", &nonce, phone_nonce);
        let udp_k = udp_key(key, &nonce, phone_nonce);
        let secure = Arc::new(SecureSocket::new(conn, send_k, recv_k, udp_k).ok()?);

        // Primer registro debe leerse dentro del handshake timeout
        let _ = secure.set_read_timeout(Some(timeout));
        let mut got = [0u8; CONFIRM.len()];
        secure.read_exact(&mut got).ok()?;
        let _ = secure.set_read_timeout(prev_read);

        if got.ct_eq(CONFIRM).unwrap_u8() == 1 {
            Some(secure)
        } else {
            None
        }
    })();

    res
}

#[cfg(test)]
pub fn client_handshake(
    mut conn: TcpStream,
    channel: &str,
    key: &[u8; 32],
) -> io::Result<Arc<SecureSocket>> {
    let mut head = [0u8; 4 + NONCE_SIZE];
    conn.read_exact(&mut head)?;
    if &head[..4] != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "la PC no pidió autenticación",
        ));
    }
    let nonce_pc = &head[4..];
    let mut phone_nonce = [0u8; NONCE_SIZE];
    rand::thread_rng().fill_bytes(&mut phone_nonce);

    let phone_mac = response(key, "phone", channel, nonce_pc, &phone_nonce);
    let mut reply = Vec::with_capacity(MAC_SIZE + NONCE_SIZE);
    reply.extend_from_slice(&phone_mac);
    reply.extend_from_slice(&phone_nonce);
    conn.write_all(&reply)?;

    let mut pc_mac = [0u8; MAC_SIZE];
    conn.read_exact(&mut pc_mac)?;
    let expected_pc = response(key, "pc", channel, nonce_pc, &phone_nonce);
    if pc_mac.ct_eq(&expected_pc).unwrap_u8() != 1 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "la PC no tiene la clave de este emparejamiento",
        ));
    }

    let send_k = session_key(key, channel, "phone", nonce_pc, &phone_nonce);
    let recv_k = session_key(key, channel, "pc", nonce_pc, &phone_nonce);
    let udp_k = udp_key(key, nonce_pc, &phone_nonce);
    let secure = Arc::new(SecureSocket::new(conn, send_k, recv_k, udp_k)?);
    secure.send_all(CONFIRM)?;
    Ok(secure)
}

fn pending_lock() -> &'static Mutex<HashMap<String, usize>> {
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Cupo de handshake en curso; se libera al soltarlo.
struct PendingSlot(&'static Mutex<HashMap<String, usize>>, String);

impl PendingSlot {
    fn acquire(ip: &str) -> Option<Self> {
        Self::acquire_in(pending_lock(), ip)
    }

    fn acquire_in(pending: &'static Mutex<HashMap<String, usize>>, ip: &str) -> Option<Self> {
        let mut map = pending.lock().unwrap_or_else(|e| e.into_inner());
        let total: usize = map.values().sum();
        let of_ip = map.get(ip).copied().unwrap_or(0);
        if total >= MAX_PENDING_HANDSHAKES || of_ip >= MAX_PENDING_PER_IP {
            return None;
        }
        map.insert(ip.to_string(), of_ip + 1);
        Some(Self(pending, ip.to_string()))
    }
}

impl Drop for PendingSlot {
    fn drop(&mut self) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = map.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                map.remove(&self.1);
            }
        }
    }
}

pub fn accept_async<F, E>(
    conn: TcpStream,
    addr: SocketAddr,
    channel: &'static str,
    on_ok: F,
    on_fail: E,
) where
    F: FnOnce(Arc<SecureSocket>, SocketAddr) + Send + 'static,
    E: FnOnce(String) + Send + 'static,
{
    let peer_ip = addr.ip().to_string();
    let Some(slot) = PendingSlot::acquire(&peer_ip) else {
        let _ = conn.shutdown(Shutdown::Both);
        drop(conn);
        note_fail(&peer_ip, on_fail);
        return;
    };

    let _ = std::thread::Builder::new()
        .name(format!("auth-{channel}"))
        .spawn(move || {
            let _slot = slot;

            match server_handshake(conn, channel) {
                Some(secure) => on_ok(secure, addr),
                None => note_fail(&peer_ip, on_fail),
            }
        });
}

pub fn note_fail<E>(peer: &str, on_fail: E)
where
    E: FnOnce(String),
{
    let now = Instant::now();
    let msg = {
        let mut map = fails_lock().lock().unwrap();
        let entry = map
            .entry(peer.to_string())
            .or_insert((None, 0));
        entry.1 += 1;
        if entry.0.is_some_and(|t| now.duration_since(t) < FAIL_LOG_EVERY) {
            return;
        }
        let count = entry.1;
        entry.0 = Some(now);
        entry.1 = 0;
        if map.len() > 256 {
            map.retain(|_, (t, _)| t.is_some_and(|t| now.duration_since(t) <= FAIL_LOG_EVERY));
        }
        if count == 1 {
            peer.to_string()
        } else {
            format!("{peer} ({count} intentos)")
        }
    };
    on_fail(msg);
}

#[cfg(test)]
pub(crate) fn test_global_key_guard() -> std::sync::MutexGuard<'static, ()> {
    static TEST_KEY_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    TEST_KEY_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn test_key_32() -> [u8; 32] {
        // Use exact test key bytes from conftest.py if needed, or any 32 bytes
        let mut b = [0u8; 32];
        for (i, x) in b.iter_mut().enumerate() {
            *x = i as u8;
        }
        b
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn test_keys_and_fingerprint() {
        let k1 = new_key();
        let k2 = new_key();
        assert_eq!(decode_key(&k1).unwrap().len(), 32);
        assert_ne!(k1, k2);
        assert!(decode_key("corta").is_none());
        assert_eq!(fingerprint("corta"), "");
        assert_eq!(fingerprint(&k1).len(), 16);
        assert_ne!(fingerprint(&k1), fingerprint(&k2));
        assert!(!fingerprint(&k1).contains(&k1));
    }

    #[test]
    fn test_replay_window_and_udp_encryption() {
        let key = udp_key(&test_key_32(), &[0u8; 16], &(0u8..16).collect::<Vec<_>>());
        let mut packet = b"MU\x00\x01opus".to_vec();
        packet.extend_from_slice(&[0u8; 5]);
        let sealed = udp_seal(&packet, &key, 3);
        assert!(!sealed.windows(4).any(|w| w == b"opus"));
        assert_eq!(udp_open(&sealed, &key), Some((3, packet.clone())));

        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert_eq!(udp_open(&tampered, &key), None);

        let other_key = udp_key(&test_key_32(), &[0u8; 16], &[0u8; 16]);
        assert_eq!(udp_open(&sealed, &other_key), None);
        assert_eq!(udp_open(b"x", &key), None);

        let mut window = ReplayWindow::new(8);
        let results: Vec<bool> = [0, 2, 1, 2, 0].into_iter().map(|n| window.accept(n)).collect();
        assert_eq!(results, vec![true, true, true, false, false]);
        assert!(window.accept(100));
        assert!(!window.accept(92));
        assert!(window.accept(93));
        assert!(!window.accept(93));
        assert!(window.accept(1_000_000_000_000));
        assert!(!window.accept(100));
    }

    /// Contra el modelo más simple: recordar todos los números y mirar si está repetido o quedó muy atrás.
    #[test]
    fn la_ventana_decide_igual_que_recordar_todo() {
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(21);
        for size in [1usize, 8, 63, 64, 65, 128, 200] {
            let mut window = ReplayWindow::new(size);
            let mut seen = std::collections::HashSet::new();
            let mut top = 1_000u64;
            for step in 0..6_000 {
                let counter = match rng.gen_range(0..10) {
                    0 => top + rng.gen_range(0..size as u64 * 2),
                    1..=4 => top + rng.gen_range(0..4),
                    _ => top.saturating_sub(rng.gen_range(0..size as u64 + 3)),
                };
                let expected = (counter > top || step == 0 || top - counter < size as u64) && !seen.contains(&counter);
                assert_eq!(window.accept(counter), expected, "ventana {size}, paso {step}, número {counter}, tope {top}");
                seen.insert(counter);
                top = if step == 0 { counter } else { top.max(counter) };
            }
        }
    }

    fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        (client, listener.accept().unwrap().0)
    }

    /// Lo que [`SecureSocket`] escribe en el cable para esos datos.
    fn wire(records: &[&[u8]]) -> Vec<u8> {
        let (client, mut server) = pair();
        let sender = SecureSocket::new(client, [7; 32], [0; 32], [0; 32]).unwrap();
        records.iter().for_each(|r| sender.send_all(r).unwrap());
        drop(sender);
        let mut out = Vec::new();
        server.read_to_end(&mut out).unwrap();
        out
    }

    fn receiver() -> (TcpStream, SecureSocket) {
        let (client, server) = pair();
        (client, SecureSocket::new(server, [0; 32], [7; 32], [0; 32]).unwrap())
    }

    #[test]
    fn lo_cifrado_llega_entero_aunque_venga_en_pedazos() {
        let bytes = wire(&[b"hola", b"", b"celular"]);
        let (mut client, socket) = receiver();
        client.set_nodelay(true).unwrap();
        let drip = std::thread::spawn(move || {
            for part in bytes.chunks(3) {
                client.write_all(part).unwrap();
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        let mut got = [0u8; 11];
        socket.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"holacelular");
        drip.join().unwrap();
        assert_eq!(socket.recv(&mut got).unwrap(), 0, "cerrar entre dos registros es un final normal");
        assert_eq!(socket.recv(&mut []).unwrap(), 0);
    }

    /// Se lee de a poco mientras entran más datos: el orden no se mezcla.
    #[test]
    fn leer_de_a_poco_no_mezcla_los_datos() {
        let (client, server) = pair();
        let sender = SecureSocket::new(client, [7; 32], [0; 32], [0; 32]).unwrap();
        let socket = SecureSocket::new(server, [0; 32], [7; 32], [0; 32]).unwrap();
        let data: Vec<u8> = (0..400_000u32).map(|i| (i * 31 % 253) as u8).collect();
        let (mut sent, mut got) = (0, Vec::new());
        let mut buf = vec![0u8; 21_001];
        while got.len() < data.len() {
            if sent < data.len() {
                let end = (sent + 23_456).min(data.len());
                sender.send_all(&data[sent..end]).unwrap();
                sent = end;
            }
            let n = socket.recv(&mut buf).unwrap();
            got.extend_from_slice(&buf[..n]);
        }
        assert!(got == data, "los datos llegaron cambiados");
    }

    #[test]
    fn un_registro_cortado_alterado_o_repetido_da_error() {
        let bytes = wire(&[b"hola"]);
        let kind = |sent: &[u8]| {
            let (mut client, socket) = receiver();
            client.write_all(sent).unwrap();
            drop(client);
            let mut buf = [0u8; 64];
            loop {
                match socket.recv(&mut buf) {
                    Ok(0) => return None,
                    Ok(_) => {}
                    Err(e) => return Some(e.kind()),
                }
            }
        };
        assert_eq!(kind(&bytes), None);
        assert_eq!(kind(&bytes[..bytes.len() - 1]), Some(io::ErrorKind::UnexpectedEof));
        assert_eq!(kind(&bytes[..2]), Some(io::ErrorKind::UnexpectedEof));
        let mut altered = bytes.clone();
        altered[6] ^= 1;
        assert_eq!(kind(&altered), Some(io::ErrorKind::InvalidData));
        assert_eq!(kind(&[&bytes[..], &bytes[..]].concat()), Some(io::ErrorKind::InvalidData), "cada registro vale una sola vez");
        for length in [GCM_TAG_SIZE as u32 - 1, (MAX_RECORD + GCM_TAG_SIZE) as u32 + 1, u32::MAX] {
            assert_eq!(kind(&length.to_be_bytes()), Some(io::ErrorKind::InvalidData));
        }
    }

    #[test]
    fn los_plazos_y_el_cierre_llegan_a_la_conexion() {
        let (client, socket) = receiver();
        let wait = Some(Duration::from_millis(50));
        socket.set_read_timeout(wait).unwrap();
        socket.set_write_timeout(wait).unwrap();
        socket.set_nodelay(true).unwrap();
        assert_eq!((socket.sock.read_timeout().unwrap(), socket.sock.write_timeout().unwrap()), (wait, wait));
        assert!(socket.sock.nodelay().unwrap());
        assert!(matches!(socket.recv(&mut [0; 4]).unwrap_err().kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock));
        socket.shutdown();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        assert_eq!((&client).read(&mut [0; 4]).unwrap(), 0);
    }

    #[test]
    fn si_la_clave_cambia_durante_el_saludo_no_entra() {
        let _guard = test_global_key_guard();
        let key = test_key_32();
        let text = URL_SAFE_NO_PAD.encode(key);
        let attempt = |change: bool| {
            set_key(&text);
            let (client, server) = pair();
            let phone = std::thread::spawn(move || {
                let mut head = [0u8; 1];
                client.peek(&mut head).unwrap();
                // La PC ya eligió la clave: ahora se cambia
                if change {
                    set_key(&new_key());
                }
                client_handshake(client, "ctl", &key)
            });
            let session = server_handshake(server, "ctl");
            let _ = phone.join().unwrap();
            session.is_some()
        };
        assert!(attempt(false));
        assert!(!attempt(true));
        set_key("");
        assert_eq!(current_key(), None);
        assert!(server_handshake(pair().1, "ctl").is_none(), "sin clave no hay saludo");
    }

    #[test]
    fn un_saludo_fallido_se_avisa_una_vez_y_despues_se_agrupa() {
        let mut avisos = Vec::new();
        note_fail("203.0.113.7", |m| avisos.push(m));
        note_fail("203.0.113.7", |m| avisos.push(m));
        assert_eq!(avisos, ["203.0.113.7"]);
    }

    #[test]
    fn test_known_vectors_cross_platform() {
        // Los mismos valores están en AuthTest.kt: si cambia un solo lado, el celular y la PC dejan de entenderse
        let key_b64 = URL_SAFE_NO_PAD.encode([0xAAu8; 32]);
        let key = decode_key(&key_b64).unwrap();
        let nonce_pc: Vec<u8> = (0u8..16).collect();
        let nonce_phone: Vec<u8> = (16u8..32).collect();

        assert_eq!(
            hex(&response(&key, "phone", "mic", &nonce_pc, &nonce_phone)),
            "b120c09f791a8c91ce303470c76df61eccb22a4bfbc8a44026261c9802edec62"
        );
        assert_eq!(
            hex(&response(&key, "pc", "mic", &nonce_pc, &nonce_phone)),
            "6a587c069b06b4d658b8ca537db9574140dfd50fa61ef0d77e61da81b399d64a"
        );
        assert_eq!(
            hex(&session_key(&key, "cam", "phone", &nonce_pc, &nonce_phone)),
            "558ea7a51473a42a8594c24f075ac10f9a6b27341d9bc3c6999cd0c4c005cc29"
        );
        let udp = udp_key(&key, &nonce_pc, &nonce_phone);
        assert_eq!(hex(&udp), "ea6efbfa529a104c897f98442d7468f91e27aaf06651881b8c5e868d101bb94e");
        assert_eq!(
            hex(&udp_seal(b"MU\x00\x01opus", &udp, 7)),
            "0000000000000000000000078576dcbaa0ec27a4d4d387ecb187d1c0d60b9d27a2fc1009"
        );

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let client_raw = TcpStream::connect(addr).unwrap();
        let (server_raw, _) = listener.accept().unwrap();

        let send_k = session_key(&key, "cam", "phone", &nonce_pc, &nonce_phone);
        let sender = SecureSocket::new(client_raw, send_k, [0u8; 32], [0u8; 32]).unwrap();
        sender.send_all(b"").unwrap();
        sender.send_all(b"hola").unwrap();
        drop(sender);

        let mut raw_wire = [0u8; 100];
        let mut s = server_raw;
        let n = s.read(&mut raw_wire).unwrap();
        // First record: 4 byte len + 16 byte tag = 20 bytes
        assert_eq!(&raw_wire[..4], &[0, 0, 0, 16]);
        // Second record starts at byte 20: len = 4 + 16 = 20 (0x14)
        assert_eq!(&raw_wire[20..24], &[0, 0, 0, 0x14]);
        assert!(n >= 44);
    }

    #[test]
    fn test_handshake_and_bidirectional_stream() {
        let key = test_key_32();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let h = std::thread::spawn(move || {
            let client = TcpStream::connect(addr).unwrap();
            client_handshake(client, "ctl", &key).unwrap()
        });

        let (server_conn, _) = listener.accept().unwrap();
        let srv = server_handshake_with_key(server_conn, "ctl", &key, HANDSHAKE_TIMEOUT).unwrap();
        let cli = h.join().unwrap();

        cli.send_all(b"hola PC").unwrap();
        let mut buf = [0u8; 4];
        srv.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"hola");
        let mut buf2 = [0u8; 16];
        let n = srv.recv(&mut buf2).unwrap();
        assert_eq!(&buf2[..n], b" PC");

        // Big payload (> MAX_RECORD)
        let big: Vec<u8> = (0..(MAX_RECORD + 12345)).map(|i| (i % 251) as u8).collect();
        let big_clone = big.clone();
        let cli_writer = std::thread::spawn(move || {
            cli.send_all(&big_clone).unwrap();
            cli
        });

        let mut got = vec![0u8; big.len()];
        srv.read_exact(&mut got).unwrap();
        assert_eq!(got, big);

        let cli = cli_writer.join().unwrap();
        srv.send_all(b"hola tel").unwrap();
        let mut reply = [0u8; 8];
        cli.read_exact(&mut reply).unwrap();
        assert_eq!(&reply, b"hola tel");
    }

    #[test]
    fn test_handshake_deadline_is_total_not_per_read() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let drip = std::thread::spawn(move || {
            let mut client = TcpStream::connect(addr).unwrap();
            // Un byte cada 100 ms: cada lectura llega a tiempo, el total no
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(100));
                if client.write_all(&[0]).is_err() {
                    break;
                }
            }
        });
        let (server, _) = listener.accept().unwrap();
        let start = Instant::now();
        let timeout = Duration::from_millis(400);
        assert!(server_handshake_with_key(server, "ctl", &test_key_32(), timeout).is_none());
        assert!(start.elapsed() < Duration::from_millis(1500));
        drip.join().unwrap();
    }

    #[test]
    fn test_pending_slots_are_limited_per_ip_and_released() {
        // Contador propio: el global lo usan a la vez los tests que hacen handshakes
        static OWN: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
        let acquire = |ip: &str| PendingSlot::acquire_in(OWN.get_or_init(Default::default), ip);
        let take = |ip: &str| (0..MAX_PENDING_PER_IP).map(|_| acquire(ip).unwrap()).collect::<Vec<_>>();
        let a = take("test-a");
        assert!(acquire("test-a").is_none());
        let b = take("test-b");
        assert!(acquire("test-c").is_none()); // tope global
        drop(a);
        assert!(acquire("test-c").is_some());
        drop(b);
    }

    #[test]
    fn test_wrong_key_and_channel_rejected() {
        let key = test_key_32();
        let wrong_key = [99u8; 32];
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let h = std::thread::spawn(move || {
            let client = TcpStream::connect(addr).unwrap();
            client_handshake(client, "ctl", &wrong_key)
        });
        let (server_conn, _) = listener.accept().unwrap();
        assert!(server_handshake_with_key(server_conn, "ctl", &key, Duration::from_millis(500)).is_none());
        assert!(h.join().unwrap().is_err());

        // Wrong channel
        let h2 = std::thread::spawn(move || {
            let client = TcpStream::connect(addr).unwrap();
            client_handshake(client, "mic", &key)
        });
        let (server_conn2, _) = listener.accept().unwrap();
        assert!(server_handshake_with_key(server_conn2, "ctl", &key, Duration::from_millis(500)).is_none());
        assert!(h2.join().unwrap().is_err());
    }
}
