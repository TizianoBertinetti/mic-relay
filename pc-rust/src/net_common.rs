//! Utilidades de red compartidas, eventos de motores y servidor TCP autenticado genérico.

use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;

use crate::auth::{self, SecureSocket};

pub const AUTH_FAIL: &str = "no está emparejado (escaneá el QR de esta PC en el teléfono), descartado";
pub const DEAD_PEER_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub enum EngineEvent {
    Log {
        level: String,
        text: String,
    },
    MicState {
        state: String,
        detail: String,
    },
    CamState {
        state: String,
        detail: String,
    },
    SpkState {
        state: String,
        detail: String,
    },
    ControlState {
        state: String,
        #[allow(dead_code)] // parte del evento, la interfaz no lo muestra
        detail: String,
    },
    ControlHello(Value),
    /// Se conectó o desconectó un micrófono del teléfono: la lista nueva.
    ControlMics(Value),
    ControlPhoneState(Value),
    /// Actualización de la app del teléfono: bytes ya pedidos y total.
    UpdateSent {
        sent: usize,
        total: usize,
    },
    /// El teléfono la tiene entera (`None`) o explica por qué no se pudo.
    UpdateFinished {
        error: Option<String>,
    },
    ControlResult {
        ok: bool,
        msg: String,
    },
    /// Se terminó de guardar una foto de la cámara: la ruta, o por qué no se pudo.
    SnapshotSaved(Result<std::path::PathBuf, String>),
    /// La cámara del teléfono usa un códec que esta PC no puede abrir (se le pide otro).
    CamCodecRejected {
        reason: String,
    },
    Vcam {
        #[allow(dead_code)] // la interfaz consulta el motor
        running: bool,
        error: String,
    },
    RecordDone,
    ToneDone {
        error: String,
    },
}

pub type Emit = Arc<dyn Fn(EngineEvent) + Send + Sync>;

#[cfg(test)]
pub fn noop_emit() -> Emit {
    Arc::new(|_| {})
}

pub fn hostname() -> String {
    if let Ok(name) = std::env::var("COMPUTERNAME") {
        if !name.trim().is_empty() {
            return name;
        }
    }
    if let Ok(name) = std::env::var("HOSTNAME") {
        if !name.trim().is_empty() {
            return name;
        }
    }
    "PC".to_string()
}

fn probe_primary_ip() -> Option<Ipv4Addr> {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("10.255.255.255:1").is_ok() {
            if let Ok(SocketAddr::V4(addr)) = sock.local_addr() {
                let ip = *addr.ip();
                if !is_loopback_or_link_local(ip) {
                    return Some(ip);
                }
            }
        }
    }
    None
}

fn is_virtual_adapter(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    // VirtualBox Host-Only suele usar 192.168.56.*
    oct[0] == 192 && oct[1] == 168 && oct[2] == 56
}

fn is_private_ipv4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    oct[0] == 10
        || (oct[0] == 172 && (16..=31).contains(&oct[1]))
        || (oct[0] == 192 && oct[1] == 168)
}

pub fn local_ips() -> Vec<String> {
    let mut ips = BTreeSet::new();
    let primary = probe_primary_ip();
    if let Some(p) = primary {
        ips.insert(p);
    }

    let host = hostname();
    if let Ok(addrs) = (host.as_str(), 0).to_socket_addrs() {
        for addr in addrs {
            if let IpAddr::V4(v4) = addr.ip() {
                ips.insert(v4);
            }
        }
    }

    best_first(ips, primary).into_iter().map(|ip| ip.to_string()).collect()
}

/// Las direcciones a las que puede llegar un teléfono, con la más probable adelante.
fn best_first(ips: BTreeSet<Ipv4Addr>, primary: Option<Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut list: Vec<Ipv4Addr> = ips
        .into_iter()
        .filter(|ip| !is_loopback_or_link_local(*ip))
        .collect();

    list.sort_by_key(|ip| {
        let tier = if Some(*ip) == primary {
            0u8
        } else if is_virtual_adapter(*ip) {
            3u8
        } else if is_private_ipv4(*ip) {
            1u8
        } else {
            2u8
        };
        (tier, ip.octets())
    });
    list
}

fn is_loopback_or_link_local(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    oct[0] == 127 || (oct[0] == 169 && oct[1] == 254)
}

pub fn primary_ip() -> String {
    if let Some(ip) = probe_primary_ip() {
        return ip.to_string();
    }
    local_ips().into_iter().next().unwrap_or_default()
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn pairing_uri(
    host: &str,
    name: &str,
    mic: u16,
    cam: u16,
    spk: u16,
    ctl: u16,
    key: &str,
) -> String {
    format!(
        "micrelay://pair?host={}&name={}&mic={}&cam={}&spk={}&ctl={}&key={}",
        percent_encode(host),
        percent_encode(name),
        mic,
        cam,
        spk,
        ctl,
        percent_encode(key),
    )
}

pub fn port_busy_error(what: &str, port: u16, err: &io::Error) -> String {
    let code = err.raw_os_error();
    let busy = matches!(code, Some(10013) | Some(10048) | Some(98));
    if busy {
        format!("El puerto {port} ({what}) está ocupado por otro programa. Cambialo en Sistema › Más ajustes.")
    } else {
        format!("El puerto {port} ({what}) no se pudo abrir. Cambialo en Sistema › Más ajustes.")
    }
}

/// Servidor TCP autenticado reutilizable (reemplaza el boilerplate repetido en los 4 motores).
pub struct TcpChannelServer {
    pub local_port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl TcpChannelServer {
    pub fn bind_and_start<F, E>(
        port: u16,
        channel: &'static str,
        on_ok: F,
        on_fail: E,
    ) -> io::Result<Self>
    where
        F: Fn(Arc<SecureSocket>, SocketAddr) + Send + Sync + 'static,
        E: Fn(String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind(("0.0.0.0", port))?;
        let local_port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let on_ok = Arc::new(on_ok);
        let on_fail = Arc::new(on_fail);

        let handle = thread::Builder::new()
            .name(format!("accept-{channel}"))
            .spawn(move || {
                // Espera sin consumir nada; `stop` la corta con una conexión propia
                loop {
                    let accepted = listener.accept();
                    if stop_flag.load(Ordering::Acquire) {
                        return;
                    }
                    let Ok((stream, addr)) = accepted else {
                        thread::sleep(Duration::from_millis(25));
                        continue;
                    };
                    let ok_cb = on_ok.clone();
                    let fail_cb = on_fail.clone();
                    auth::accept_async(
                        stream,
                        addr,
                        channel,
                        move |sec, a| ok_cb(sec, a),
                        move |peer| fail_cb(peer),
                    );
                }
            })?;

        Ok(Self {
            local_port,
            stop,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        self.stop.store(true, Ordering::Release);
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, self.local_port));
        // Si algo bloquea hasta la conexión con uno mismo, no se cuelga el cierre
        if TcpStream::connect_timeout(&own, Duration::from_secs(1)).is_ok() || handle.is_finished() {
            let _ = handle.join();
        }
    }
}

impl Drop for TcpChannelServer {
    fn drop(&mut self) {
        self.stop();
    }
}

// ---------------------------------------------------------------------------
// Túnel USB (ADB) y diagnóstico de red
// ---------------------------------------------------------------------------

pub fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Dónde queda el adb que baja la app cuando la PC no tiene uno.
pub fn own_adb_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| std::path::Path::new(&d).join("MicRelay").join("adb"))
}

/// adb deja un servidor corriendo que hereda la carpeta de trabajo: con la del programa, no se la podría mover ni borrar.
pub fn adb_command() -> Command {
    static FOUND: Mutex<Option<String>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    // Sin ninguno instalado se vuelve a buscar: puede aparecer en cualquier momento
    if found.is_none() {
        *found = adb_program();
    }
    let mut cmd = hidden_command(found.as_deref().unwrap_or("adb"));
    cmd.current_dir(std::env::temp_dir());
    cmd
}

fn adb_program() -> Option<String> {
    if hidden_command("adb")
        .current_dir(std::env::temp_dir())
        .arg("version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        return Some("adb".to_string());
    }
    let mut candidates = Vec::new();
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(format!("{local}\\Android\\Sdk\\platform-tools\\adb.exe"));
    }
    if let Ok(sdk) = std::env::var("ANDROID_HOME").or_else(|_| std::env::var("ANDROID_SDK_ROOT")) {
        candidates.push(format!("{sdk}\\platform-tools\\adb.exe"));
    }
    if let Some(own) = own_adb_dir() {
        candidates.push(own.join("platform-tools").join("adb.exe").to_string_lossy().into_owned());
    }
    candidates.into_iter().find(|c| std::path::Path::new(c).exists())
}

/// Abre los cuatro puertos por el cable del equipo `serial`. Lanza procesos: no llamar en el hilo de la UI.
pub fn setup_adb_usb(serial: &str, ports: [u16; 4]) -> Result<(), String> {
    for port in ports {
        let spec = format!("tcp:{port}");
        let res = adb_command()
            .args(["-s", serial, "reverse", &spec, &spec])
            .output()
            .map_err(|e| format!("adb reverse falló: {e}"))?;
        if !res.status.success() {
            let err = String::from_utf8_lossy(&res.stderr);
            return Err(format!("No se pudo abrir el túnel en puerto {port}: {}", err.trim()));
        }
        own_tunnels().insert((serial.to_string(), port));
    }
    Ok(())
}

/// Túneles que abrió esta app: al salir se quitan solo esos, no los de otras herramientas.
fn own_tunnels() -> std::sync::MutexGuard<'static, BTreeSet<(String, u16)>> {
    static TUNNELS: Mutex<BTreeSet<(String, u16)>> = Mutex::new(BTreeSet::new());
    TUNNELS.lock().unwrap_or_else(|e| e.into_inner())
}

fn remove_args(serial: &str, port: u16) -> [String; 5] {
    ["-s", serial, "reverse", "--remove", &format!("tcp:{port}")].map(str::to_string)
}

pub fn clear_adb_usb() {
    let tunnels = std::mem::take(&mut *own_tunnels());
    if tunnels.is_empty() {
        return;
    }
    for (serial, port) in tunnels {
        let _ = adb_command().args(remove_args(&serial, port)).output();
    }
}

#[derive(Debug, Clone)]
pub struct NetDiagnostic {
    pub profile: String,
    pub is_public: bool,
    pub detail: String,
}

impl Default for NetDiagnostic {
    fn default() -> Self {
        Self {
            profile: "Desconocida".to_string(),
            is_public: false,
            detail: String::new(),
        }
    }
}

pub fn diagnose_network() -> NetDiagnostic {
    #[cfg(windows)]
    {
        // Con la ruta completa: por nombre, Windows busca antes en la carpeta del .exe
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        let out = hidden_command(&format!("{root}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"))
            .args([
                "-NoProfile",
                "-Command",
                "Get-NetConnectionProfile | Select-Object -First 1 | ForEach-Object { \"$($_.Name)|$($_.NetworkCategory)\" }",
            ])
            .output();
        if let Ok(o) = out {
            if o.status.success() {
                let raw = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if let Some((name, cat)) = raw.split_once('|') {
                    let is_public = cat.eq_ignore_ascii_case("Public");
                    let detail = if is_public {
                        format!("Red «{name}» marcada como Pública: Windows Firewall puede bloquear al teléfono.")
                    } else {
                        format!("Red «{name}» ({cat}) lista para recibir conexiones.")
                    };
                    return NetDiagnostic {
                        profile: format!("{name} ({cat})"),
                        is_public,
                        detail,
                    };
                }
            }
        }
    }
    NetDiagnostic::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_direccion_mas_probable_va_adelante() {
        let ip = |text: &str| text.parse::<Ipv4Addr>().unwrap();
        let all = ["192.168.56.1", "8.8.4.4", "172.32.0.1", "172.16.0.9", "172.31.0.9", "10.0.0.5", "192.168.0.7", "192.169.0.1", "169.254.3.3", "169.253.0.1", "127.0.0.1"];
        let sorted = |primary: Option<&str>| {
            best_first(all.iter().map(|t| ip(t)).collect(), primary.map(ip)).iter().map(Ipv4Addr::to_string).collect::<Vec<_>>()
        };
        let private = ["10.0.0.5", "172.16.0.9", "172.31.0.9", "192.168.0.7"];
        let public = ["8.8.4.4", "169.253.0.1", "172.32.0.1", "192.169.0.1"];
        assert_eq!(sorted(None), [&private[..], &public, &["192.168.56.1"]].concat());
        // La que usa Windows para salir gana siempre, aunque parezca virtual
        assert_eq!(sorted(Some("192.168.56.1")), [&["192.168.56.1"][..], &private, &public].concat());
    }

    #[test]
    fn el_qr_lleva_los_datos_escritos_para_una_direccion() {
        assert_eq!(
            pairing_uri("10.0.0.5", "PC de Ñandú & co.", 1, 2, 3, 4, "a-b_c="),
            "micrelay://pair?host=10.0.0.5&name=PC+de+%C3%91and%C3%BA+%26+co.&mic=1&cam=2&spk=3&ctl=4&key=a-b_c%3D"
        );
    }

    #[test]
    fn un_puerto_ocupado_se_distingue_de_otro_error() {
        let taken = TcpListener::bind(("0.0.0.0", 0)).unwrap();
        let port = taken.local_addr().unwrap().port();
        let error = TcpChannelServer::bind_and_start(port, "ctl", |_, _| {}, |_| {}).err().unwrap();
        assert!(port_busy_error("control", port, &error).contains("ocupado por otro programa"));
        assert!(port_busy_error("control", port, &io::ErrorKind::Other.into()).contains("no se pudo abrir"));
    }

    #[test]
    fn el_servidor_atiende_y_cierra_enseguida() {
        let (tell, heard) = std::sync::mpsc::channel();
        let mut server = TcpChannelServer::bind_and_start(0, "ctl", |_, _| {}, move |peer| tell.send(peer).unwrap()).unwrap();
        let port = server.local_port;
        // Alguien que se conecta y corta: el saludo falla y se avisa
        drop(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap());
        assert!(heard.recv_timeout(Duration::from_secs(5)).unwrap().starts_with("127.0.0.1"));
        let start = std::time::Instant::now();
        server.stop();
        server.stop();
        assert!(start.elapsed() < Duration::from_millis(500), "tardó {:?}", start.elapsed());
        assert!(heard.try_recv().is_err(), "cerrar no cuenta como un intento fallido");
        // El puerto queda libre para volver a abrirlo
        TcpChannelServer::bind_and_start(port, "ctl", |_, _| {}, |_| {}).unwrap();
    }

    #[test]
    fn test_only_own_tunnels_are_removed() {
        assert!(own_tunnels().is_empty());
        assert_eq!(remove_args("ABC", 5005), ["-s", "ABC", "reverse", "--remove", "tcp:5005"]);
    }
}
