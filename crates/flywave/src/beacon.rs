//! Tells the local network where Soloist listens while it waits to be chosen
//! from a Spotify app. Soloist does so itself, but on one network adapter that
//! Windows picks. With a VPN installed that is often a virtual one, and phones
//! never see it. This only repeats the address: signing in stays between
//! Spotify's app and Soloist.

use socket2::{Domain, Protocol, Socket, Type};
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::path::Path;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::Duration;

const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
const SERVICE: &str = "_spotify-connect._tcp.local";
const EVERY: Duration = Duration::from_secs(1);
const TTL: u32 = 120;

/// Repeats the announcement until dropped.
pub struct Beacon {
    stop: Option<Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Beacon {
    /// `None` until the player listens on the network.
    pub fn start(exe: &Path) -> Option<Self> {
        Some(Self::announce(listening_port(exe)?))
    }

    fn announce(port: u16) -> Self {
        let (stop, stopped) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = {
                send(port, TTL);
                stopped.recv_timeout(EVERY)
            } {}
            // Takes the entry back.
            send(port, 0);
        });
        Self {
            stop: Some(stop),
            thread: Some(thread),
        }
    }
}

impl Drop for Beacon {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn send(port: u16, ttl: u32) {
    for ip in networks() {
        // Kept open only to send, as other programs share this port.
        let _ = (|| -> std::io::Result<()> {
            let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            socket.set_reuse_address(true)?;
            socket.set_multicast_if_v4(&ip)?;
            socket.set_multicast_ttl_v4(255)?;
            // Phones ignore announcements from any other port.
            socket.bind(&SocketAddrV4::new(ip, 5353).into())?;
            socket.send_to(&packet(ip, port, ttl), &GROUP.into())?;
            Ok(())
        })();
    }
}

fn networks() -> Vec<Ipv4Addr> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(ip) => Some(ip),
            IpAddr::V6(_) => None,
        })
        .filter(|ip| !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified())
        .collect()
}

fn put_name(out: &mut Vec<u8>, labels: &[&str]) {
    for label in labels.iter().flat_map(|l| l.split('.')) {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
}

/// An unsolicited mDNS answer with everything a phone needs to connect.
fn packet(ip: Ipv4Addr, port: u16, ttl: u32) -> Vec<u8> {
    const PTR: u16 = 12;
    const TXT: u16 = 16;
    const SRV: u16 = 33;
    const A: u16 = 1;
    const IN: u16 = 1;
    /// This record replaces older ones.
    const UNIQUE: u16 = 0x8001;
    // Two computers can have Fly Wave open. The name people see comes from
    // Soloist itself, not from here.
    let name = &format!("flywave-{port}");
    let host = format!("{name}.local");
    let mut out = Vec::with_capacity(256);
    for word in [0u16, 0x8400, 0, 4, 0, 0] {
        out.extend(word.to_be_bytes());
    }
    let mut record = |labels: &[&str], kind: u16, class: u16, data: &[u8]| {
        put_name(&mut out, labels);
        out.extend(kind.to_be_bytes());
        out.extend(class.to_be_bytes());
        out.extend(ttl.to_be_bytes());
        out.extend((data.len() as u16).to_be_bytes());
        out.extend_from_slice(data);
    };
    let mut entry = Vec::new();
    put_name(&mut entry, &[name, SERVICE]);
    record(&[SERVICE], PTR, IN, &entry);
    let mut target = vec![0, 0, 0, 0];
    target.extend(port.to_be_bytes());
    put_name(&mut target, &[&host]);
    record(&[name, SERVICE], SRV, UNIQUE, &target);
    let mut text = Vec::new();
    for pair in ["VERSION=1.0", "CPath=/zc", "Stack=SP"] {
        text.push(pair.len() as u8);
        text.extend_from_slice(pair.as_bytes());
    }
    record(&[name, SERVICE], TXT, UNIQUE, &text);
    record(&[&host], A, UNIQUE, &ip.octets());
    out
}

/// The port where this program waits for Spotify's apps. Its control port is
/// open to this computer only, so it is never the one returned.
#[cfg(windows)]
pub fn listening_port(exe: &Path) -> Option<u16> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    const AF_INET: u32 = 2;
    let mut size = 0u32;
    let mut table: Vec<u32> = Vec::new();
    // The table can grow between asking for its size and reading it.
    for _ in 0..4 {
        let into = (!table.is_empty()).then(|| table.as_mut_ptr().cast());
        // SAFETY: `size` is the length of `table` in bytes, or zero with none.
        let code = unsafe {
            GetExtendedTcpTable(into, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0)
        };
        if code == 0 && !table.is_empty() {
            let count = table[0] as usize;
            let row = size_of::<MIB_TCPROW_OWNER_PID>() / size_of::<u32>();
            return table[1..].chunks_exact(row).take(count).find_map(|r| {
                // State, local address, local port, remote address and port, process.
                let port = u16::from_be(r[2] as u16);
                (r[1] == 0
                    && crate::instance::process_path(r[5]).is_some_and(|p| same_file(&p, exe)))
                .then_some(port)
            });
        }
        table = vec![0; size as usize / size_of::<u32>() + 64];
        size = (table.len() * size_of::<u32>()) as u32;
    }
    None
}
#[cfg(not(windows))]
pub fn listening_port(_: &Path) -> Option<u16> {
    None
}

#[cfg(windows)]
fn same_file(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    plain(a) == plain(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_announcement_is_well_formed() {
        let p = packet(Ipv4Addr::new(192, 168, 1, 9), 41720, 120);
        assert_eq!(p[..12], [0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0]);
        let mut service = Vec::new();
        put_name(&mut service, &[SERVICE]);
        assert_eq!(service, b"\x10_spotify-connect\x04_tcp\x05local\0");
        assert_eq!(p[12..12 + service.len()], service);
        assert!(p.windows(14).any(|w| w == b"\x0dflywave-41720"));
        assert!(p.windows(10).any(|w| w == b"\x09CPath=/zc"));
        assert!(p.windows(2).any(|w| w == 41720u16.to_be_bytes()));
        assert!(p.ends_with(&[0, 4, 192, 168, 1, 9]));
    }

    #[test]
    #[cfg(windows)]
    fn only_ports_open_to_the_network_are_found() {
        let exe = std::env::current_exe().unwrap();
        let _local = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let open = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
        assert_eq!(listening_port(&exe), Some(open.local_addr().unwrap().port()));
        assert_eq!(listening_port(Path::new("C:/nobody.exe")), None);
    }

    /// Announces the player that is already waiting, given its path.
    #[test]
    #[ignore = "announces a running Soloist on the local network"]
    fn live_announce() {
        let exe = std::env::var("FLYWAVE_SOLOIST_EXE").expect("path");
        let beacon = Beacon::start(Path::new(&exe)).expect("a waiting player");
        eprintln!("port {:?} on {:?}", listening_port(Path::new(&exe)), networks());
        std::thread::sleep(Duration::from_secs(25));
        drop(beacon);
    }
}
