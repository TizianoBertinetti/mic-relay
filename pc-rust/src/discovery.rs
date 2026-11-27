//! Descubrimiento automático en red local mediante UDP broadcast en el puerto 5010.

use std::collections::{BTreeSet, HashMap};
use std::net::UdpSocket;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::Serialize;

use crate::net_common::local_ips;

pub const DISCOVERY_PORT: u16 = 5010;
pub const INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct BeaconInfo {
    pub name: String,
    pub mic: u16,
    pub cam: u16,
    pub spk: u16,
    pub ctl: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
}

#[derive(Serialize)]
struct BeaconPacket {
    app: &'static str,
    v: u8,
    #[serde(flatten)]
    info: BeaconInfo,
}

pub fn broadcast_targets_from_ips(ips: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = vec!["255.255.255.255".to_string()];
    seen.insert("255.255.255.255".to_string());
    for ip in ips {
        let parts: Vec<&str> = ip.split('.').collect();
        if parts.len() == 4 {
            let bcast = format!("{}.{}.{}.255", parts[0], parts[1], parts[2]);
            if seen.insert(bcast.clone()) {
                out.push(bcast);
            }
        }
    }
    out
}

pub fn broadcast_targets() -> Vec<String> {
    broadcast_targets_from_ips(&local_ips())
}

struct StopSignal {
    stopped: Mutex<bool>,
    cv: Condvar,
}

impl StopSignal {
    fn new() -> Self {
        Self {
            stopped: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    fn stop(&self) {
        if let Ok(mut g) = self.stopped.lock() {
            *g = true;
            self.cv.notify_all();
        }
    }

    fn wait_timeout(&self, dur: Duration) -> bool {
        let Ok(guard) = self.stopped.lock() else {
            return true;
        };
        if *guard {
            return true;
        }
        let (guard, _) = self.cv.wait_timeout(guard, dur).unwrap();
        *guard
    }
}

pub struct Beacon {
    info_fn: Arc<dyn Fn() -> BeaconInfo + Send + Sync>,
    port: u16,
    targets_override: Option<Vec<String>>,
    stop: Option<Arc<StopSignal>>,
    thread: Option<JoinHandle<()>>,
}

impl Beacon {
    pub fn new(info_fn: Arc<dyn Fn() -> BeaconInfo + Send + Sync>) -> Self {
        Self {
            info_fn,
            port: DISCOVERY_PORT,
            targets_override: None,
            stop: None,
            thread: None,
        }
    }

    #[cfg(test)]
    fn new_with_port_and_targets(
        info_fn: Arc<dyn Fn() -> BeaconInfo + Send + Sync>,
        port: u16,
        targets: Vec<String>,
    ) -> Self {
        Self {
            info_fn,
            port,
            targets_override: Some(targets),
            stop: None,
            thread: None,
        }
    }

    pub fn start(&mut self) {
        if self.thread.is_some() {
            return;
        }
        let stop = Arc::new(StopSignal::new());
        let stop_c = stop.clone();
        let info_fn = self.info_fn.clone();
        let port = self.port;
        let targets_override = self.targets_override.clone();

        let handle = thread::Builder::new()
            .name("discovery-beacon".to_string())
            .spawn(move || {
                let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
                    return;
                };
                let _ = sock.set_broadcast(true);
                let mut if_socks: HashMap<String, UdpSocket> = HashMap::new();
                loop {
                    let pkt = BeaconPacket {
                        app: "micrelay",
                        v: 1,
                        info: info_fn(),
                    };
                    if let Ok(payload) = serde_json::to_vec(&pkt) {
                        if let Some(ref targets) = targets_override {
                            for target in targets {
                                let _ = sock.send_to(&payload, (target.as_str(), port));
                            }
                        } else {
                            let ips = local_ips();
                            let targets = broadcast_targets_from_ips(&ips);
                            for target in &targets {
                                let _ = sock.send_to(&payload, (target.as_str(), port));
                            }
                            for ip in ips {
                                if !if_socks.contains_key(&ip) {
                                    if let Ok(s) = UdpSocket::bind((ip.as_str(), 0)) {
                                        let _ = s.set_broadcast(true);
                                        if_socks.insert(ip.clone(), s);
                                    }
                                }
                                if let Some(s) = if_socks.get(&ip) {
                                    let _ = s.send_to(&payload, ("255.255.255.255", port));
                                    let parts: Vec<&str> = ip.split('.').collect();
                                    if parts.len() == 4 {
                                        let bcast = format!("{}.{}.{}.255", parts[0], parts[1], parts[2]);
                                        let _ = s.send_to(&payload, (bcast.as_str(), port));
                                    }
                                }
                            }
                        }
                    }
                    if stop_c.wait_timeout(INTERVAL) {
                        break;
                    }
                }
            })
            .ok();

        self.stop = Some(stop);
        self.thread = handle;
    }

    pub fn stop(&mut self) {
        if let Some(s) = self.stop.take() {
            s.stop();
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Beacon {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn test_broadcast_targets() {
        let ips = vec![
            "192.168.0.10".to_string(),
            "10.0.0.5".to_string(),
            "192.168.0.20".to_string(),
        ];
        assert_eq!(
            broadcast_targets_from_ips(&ips),
            vec!["255.255.255.255", "192.168.0.255", "10.0.0.255"]
        );
    }

    #[test]
    fn test_beacon_announces_ports() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let port = rx.local_addr().unwrap().port();

        let mut beacon = Beacon::new_with_port_and_targets(
            Arc::new(|| BeaconInfo {
                name: "PC-prueba".to_string(),
                mic: 5005,
                cam: 5006,
                spk: 5008,
                ctl: 5009,
                id: String::new(),
            }),
            port,
            vec!["127.0.0.1".to_string()],
        );
        beacon.start();
        let mut buf = [0u8; 1024];
        let (n, _) = rx.recv_from(&mut buf).unwrap();
        beacon.stop();

        let val: Value = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!(val["app"], "micrelay");
        assert_eq!(val["v"], 1);
        assert_eq!(val["name"], "PC-prueba");
        assert_eq!(val["mic"], 5005);
        assert_eq!(val["cam"], 5006);
        assert_eq!(val["spk"], 5008);
        assert_eq!(val["ctl"], 5009);
    }
}
