// The phone over the network, the way Xcode reaches a phone on Wi-Fi:
// RemotePairing. Lockdown's pairing record gets a lockdown session over
// Wi-Fi but the phone won't run CoreDevice's tunnel through it, so this has
// its own trust, made once on the cable (`pair_over_usb`) and kept in
// ~/.local/state/dotshell/iphone-remote.plist.
//
// On Wi-Fi the phone's remotepairingd listens on a port it advertises over
// Bonjour as _remotepairing._tcp. We prove who we are there with the saved
// record (pair-verify), ask it to open a tunnel port, and run the same
// CoreDevice tunnel as on USB over that port (TLS keyed with the session's
// secret). What comes out is the same userspace TCP adapter and RSD
// service list the USB route gives, so the screen, touch and keys code
// doesn't know the difference.

use idevice::{
    IdeviceError, IdeviceService, RemoteXpcClient,
    provider::IdeviceProvider,
    remote_pairing::{
        PeerDevice, RemotePairingClient, RemotePairingLockdownService, RpPairingFile, RpPairingSocket, RpPairingSocketProvider, connect_tls_psk_tunnel_native, errors::RemotePairingError,
    },
    rsd::RsdHandshake,
    tcp::{adapter::Adapter, handle::AdapterHandle},
};
use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;

/// The open control connection a Wi-Fi tunnel was asked for on. It stays
/// open as long as the tunnel: the phone may tie the tunnel to it.
pub type Control = RemotePairingClient<RpPairingSocket<TcpStream>>;

const SERVICE: &str = "_remotepairing._tcp.local";
const UNTRUSTED_TUNNEL: &str = "com.apple.internal.dt.coredevice.untrusted.tunnelservice";
const NO_TRUST: &str = "nobody tapped Trust on the phone in time";

pub fn state_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".local/state/dotshell")
}

/// Where the RemotePairing record lives unless --remote-pairing says.
pub fn record_path() -> PathBuf {
    state_dir().join("iphone-remote.plist")
}

/// The address the phone last answered on: the fallback when Bonjour
/// doesn't find it (another network, Tailscale, a quiet phone).
fn last_addr_path() -> PathBuf {
    state_dir().join("iphone-remote.addr")
}

pub fn read_record(path: &Path) -> Option<RpPairingFile> {
    RpPairingFile::from_bytes(&std::fs::read(path).ok()?).ok()
}

/// This laptop's name, which the phone shows when it asks to trust it.
fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "dotmirror".into())
}

/// Writes a secret: only we can read it, and a half-written file never
/// replaces a good one.
fn save_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Proves the record to the phone, or, if the phone doesn't know it, makes
/// a new pairing (the phone may ask Trust This Computer?). Gives whether a
/// new pairing was made. Never waits on the phone for more than a minute
/// and a half.
async fn verify_or_pair<R: RpPairingSocketProvider>(mut rpc: RemotePairingClient<R>, record: &mut RpPairingFile, say: &dyn Fn(&str)) -> Result<bool, String> {
    timeout(Duration::from_secs(15), rpc.attempt_pair_verify()).await.map_err(|_| "the phone didn't answer".to_string())?.map_err(|e| format!("{e:?}"))?;
    match timeout(Duration::from_secs(15), rpc.validate_pairing(record)).await {
        Err(_) => return Err("the phone didn't answer pair-verify".into()),
        Ok(Ok(())) => return Ok(false),
        // Not known (or not any more): pair afresh on the same connection,
        // as idevice's own connect() does.
        Ok(Err(e)) => eprintln!("dotmirror: the phone doesn't know the Wi-Fi pairing yet ({e:?}); pairing"),
    }
    say("Tap Trust on the phone to allow Phone screen over Wi-Fi");
    // An iPhone asks on its screen and needs no code; the callback is for
    // devices that show one, which an iPhone doesn't.
    match timeout(Duration::from_secs(90), rpc.pair(record, async || "000000".to_string())).await {
        Err(_) => Err(NO_TRUST.into()),
        Ok(Err(e)) => Err(format!("{e:?}")),
        Ok(Ok(())) => Ok(true),
    }
}

/// Once on the cable (checked on each USB connect, cheap when done): make
/// sure the phone trusts our RemotePairing record, pairing if it doesn't,
/// and keep the record. Pairs through CoreDevice's untrusted tunnel service
/// in the USB tunnel, as Xcode does, or through remotepairingd's lockdown
/// service when that fails.
pub async fn pair_over_usb(adapter: &mut AdapterHandle, handshake: &RsdHandshake, provider: &dyn IdeviceProvider, path: &Path, say: &dyn Fn(&str)) -> Result<(), String> {
    let host = host_name();
    let existing = read_record(path);
    let had = existing.is_some();
    let mut record = existing.unwrap_or_else(|| RpPairingFile::generate(&host));

    let via_tunnel = async {
        let port = handshake.services.get(UNTRUSTED_TUNNEL).map(|s| s.port).ok_or("no untrusted tunnel service")?;
        let conn = timeout(Duration::from_secs(10), async {
            let stream = adapter.connect(port).await.map_err(|e| format!("tunnel service: {e:?}"))?;
            let mut conn = RemoteXpcClient::new(stream).await.map_err(|e| format!("tunnel service: {e:?}"))?;
            conn.do_handshake().await.map_err(|e| format!("tunnel service handshake: {e:?}"))?;
            Ok::<_, String>(conn)
        })
        .await
        .map_err(|_| "the tunnel service didn't answer".to_string())??;
        let mut conn = conn;
        // The service greets first; what it says doesn't matter.
        let _ = timeout(Duration::from_secs(5), conn.recv_root()).await;
        verify_or_pair(RemotePairingClient::new(conn, &host), &mut record, say).await
    };
    let fresh = match via_tunnel.await {
        Ok(fresh) => fresh,
        // The phone asked and the answer was no (or none): asking again
        // another way would only keep the screen waiting.
        Err(first) if first.contains(NO_TRUST) || first.contains("PairingRejected") => return Err(first),
        Err(first) => {
            eprintln!("dotmirror: Wi-Fi pairing through the tunnel service: {first}; trying lockdown's");
            let service = timeout(Duration::from_secs(10), RemotePairingLockdownService::connect(provider))
                .await
                .map_err(|_| format!("{first}; lockdown's remotepairingd didn't answer"))?
                .map_err(|e| format!("{first}; lockdown's remotepairingd: {e:?}"))?;
            let rpc = service.into_client(&host).map_err(|e| format!("{first}; lockdown's remotepairingd: {e:?}"))?;
            verify_or_pair(rpc, &mut record, say).await.map_err(|e| format!("{first}; lockdown's remotepairingd: {e}"))?
        }
    };
    if fresh || !had {
        save_private(path, &record.to_bytes())?;
        eprintln!("dotmirror: Wi-Fi pairing saved to {}", path.display());
    }
    Ok(())
}

/// Why a Wi-Fi tunnel didn't come up, worded for the window.
pub enum Failure {
    /// Nothing answered at that address.
    Unreachable(String),
    /// The phone is there, but that door of it is shut: iOS opens it only
    /// while the phone is on some Wi-Fi (seen on mobile data, over Tailscale).
    Shut(String),
    /// The phone answered but doesn't know our record.
    Untrusted,
    Other(String),
}

impl Failure {
    pub fn message(&self) -> String {
        match self {
            Failure::Unreachable(e) => {
                eprintln!("dotmirror: {e}");
                "The phone didn’t answer. Unlock it, and put it on this Wi-Fi or turn on its Tailscale. A cable works too.".into()
            }
            Failure::Shut(e) => {
                eprintln!("dotmirror: {e}");
                "The phone is on mobile data, and it only shares its screen on Wi-Fi. Any Wi-Fi will do.".into()
            }
            Failure::Untrusted => "The phone no longer trusts this laptop over Wi-Fi: plug it in once and open Phone screen again.".into(),
            Failure::Other(e) => {
                eprintln!("dotmirror: {e}");
                "The phone stopped answering. Unlock it and keep it awake.".into()
            }
        }
    }
}

/// Whether an address is a tailnet's: there it is surely the phone's own (on
/// a network the last one it had may be anybody's by now).
fn tailnet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64,
        IpAddr::V6(a) => a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

async fn dial(addr: SocketAddr) -> Result<TcpStream, Failure> {
    let s = match timeout(Duration::from_secs(4), TcpStream::connect(addr)).await {
        Err(_) => return Err(Failure::Unreachable(format!("{addr}: timed out"))),
        Ok(Err(e)) if e.kind() == io::ErrorKind::ConnectionRefused && tailnet(addr.ip()) => return Err(Failure::Shut(format!("{addr}: {e}"))),
        Ok(Err(e)) => return Err(Failure::Unreachable(format!("{addr}: {e}"))),
        Ok(Ok(s)) => s,
    };
    let _ = s.set_nodelay(true);
    let slow: Vec<u64> = std::env::var("DOTMIRROR_SLOW").unwrap_or_default().split(',').filter_map(|n| n.parse().ok()).collect();
    match slow[..] {
        [ms, kb, ref dead @ ..] => slowed(s, ms, kb, dead.first().copied()).await.map_err(|e| Failure::Other(format!("slowed: {e}"))),
        _ => Ok(s),
    }
}

/// To try things: the same connection as a far or poor network would have it
/// (DOTMIRROR_SLOW=<ms each way>,<kbit/s>), and one that says no more after a
/// while, as when the network under it is gone (,<seconds>).
async fn slowed(far: TcpStream, ms: u64, kb: u64, dead: Option<u64>) -> io::Result<TcpStream> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let (near, ours) = tokio::join!(TcpStream::connect(l.local_addr()?), l.accept());
    let (near, ours) = (near?, ours?.0);
    let end = dead.map(|s| Instant::now() + Duration::from_secs(s));
    let _ = (near.set_nodelay(true), ours.set_nodelay(true));
    let ((fr, fw), (or, ow)) = (far.into_split(), ours.into_split());
    for (mut r, mut w) in [(fr, ow), (or, fw)] {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<(Instant, Vec<u8>)>(64);
        tokio::spawn(async move {
            let mut buf = vec![0; 16 << 10];
            while let Ok(n @ 1..) = r.read(&mut buf).await {
                if tx.send((Instant::now(), buf[..n].to_vec())).await.is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            let mut free = Instant::now();
            while let Some((at, b)) = rx.recv().await {
                free = free.max(at) + Duration::from_micros(b.len() as u64 * 8000 / kb.max(1));
                tokio::time::sleep_until((free + Duration::from_millis(ms)).into()).await;
                if end.is_some_and(|e| Instant::now() > e) {
                    std::future::pending::<()>().await;
                }
                if w.write_all(&b).await.is_err() {
                    break;
                }
            }
        });
    }
    Ok(near)
}

fn other(what: &str) -> impl Fn(IdeviceError) -> Failure + '_ {
    move |e| Failure::Other(format!("{what}: {e:?}"))
}

/// Bounds a step that waits on the phone.
async fn within<T>(what: &str, f: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
    timeout(Duration::from_secs(15), f).await.unwrap_or_else(|_| Err(Failure::Other(format!("{what}: the phone stopped answering"))))
}

/// The CoreDevice tunnel over the network, from the phone's remotepairing
/// port, and the RSD service list at its far end.
pub async fn tunnel(addr: SocketAddr, record: &mut RpPairingFile) -> Result<(AdapterHandle, RsdHandshake, Control), Failure> {
    let control = dial(addr).await?;
    let mut rpc = RemotePairingClient::new(RpPairingSocket::new(control), &host_name());
    within("handshake", async { rpc.attempt_pair_verify().await.map_err(other("handshake")) }).await?;
    within("pair-verify", async {
        match rpc.validate_pairing(record).await {
            Ok(()) => Ok(()),
            Err(IdeviceError::RemotePairing(RemotePairingError::PairVerifyFailed)) => Err(Failure::Untrusted),
            Err(e) => Err(Failure::Other(format!("pair-verify: {e:?}"))),
        }
    })
    .await?;
    let port = within("tunnel port", async { rpc.create_tcp_listener().await.map_err(other("tunnel port")) }).await?;
    let stream = dial(SocketAddr::new(addr.ip(), port)).await?;
    let key = rpc.encryption_key().to_vec();
    let cd = within("tunnel", async { connect_tls_psk_tunnel_native(Unblocking::new(stream), &key).await.map_err(other("tunnel")) }).await?;
    let ours: IpAddr = cd.info.client_address.parse().map_err(|e| Failure::Other(format!("tunnel address: {e}")))?;
    let theirs: IpAddr = cd.info.server_address.parse().map_err(|e| Failure::Other(format!("tunnel address: {e}")))?;
    let (mtu, rsd_port) = (cd.info.mtu as usize, cd.info.server_rsd_port);
    let mut adapter = Adapter::new(Box::new(cd.into_inner()), ours, theirs);
    // As CoreDeviceProxy sizes it on USB.
    adapter.set_mss(mtu.clamp(1280, 8192) - 60);
    let mut adapter = adapter.to_async_handle();
    let rsd = within("RSD", async { adapter.connect(rsd_port).await.map_err(|e| Failure::Other(format!("RSD: {e:?}"))) }).await?;
    let handshake = within("RSD handshake", async { RsdHandshake::new(rsd).await.map_err(other("RSD handshake")) }).await?;
    Ok((adapter, handshake, rpc))
}

/// Tries each address in turn; gives the first that makes a tunnel. When
/// none does, the most telling reason: not trusted beats not answering.
pub async fn tunnel_any(addrs: &[SocketAddr], record: &mut RpPairingFile) -> Result<(SocketAddr, (AdapterHandle, RsdHandshake, Control)), Failure> {
    let mut worst: Option<Failure> = None;
    for &addr in addrs {
        eprintln!("dotmirror: trying the phone at {addr}");
        match tunnel(addr, record).await {
            Ok(link) => {
                let _ = std::fs::create_dir_all(state_dir());
                let _ = std::fs::write(last_addr_path(), addr.to_string());
                return Ok((addr, link));
            }
            Err(f) => {
                eprintln!("dotmirror: {addr}: {}", f.message());
                let rank = |f: &Failure| match f {
                    Failure::Unreachable(_) => 0,
                    Failure::Shut(_) => 1,
                    Failure::Other(_) => 2,
                    Failure::Untrusted => 3,
                };
                if worst.as_ref().is_none_or(|w| rank(&f) >= rank(w)) {
                    worst = Some(f);
                }
            }
        }
    }
    Err(worst.unwrap_or_else(|| Failure::Unreachable("no address".into())))
}

/// Where to look for the phone, best first: what Bonjour finds on this
/// network (the one whose auth tag our record vouches for first), then
/// `host` (say its tailnet address) on `port` or the last port it used,
/// then the last address it answered on. Tailscale carries the
/// remotepairing port (seen answering on the phone's tailnet address),
/// though not Bonjour.
pub async fn candidates(record: &RpPairingFile, host: Option<IpAddr>, port: Option<u16>) -> Vec<SocketAddr> {
    let found = discover(record, host).await;
    let last: Option<SocketAddr> = std::fs::read_to_string(last_addr_path()).ok().and_then(|s| s.trim().parse().ok());
    let mut out: Vec<SocketAddr> = vec![];
    let mut push = |a: SocketAddr| {
        if !out.contains(&a) {
            out.push(a);
        }
    };
    for f in found.iter().filter(|f| f.vouched(record) == Some(true)) {
        push(f.addr);
    }
    for f in found.iter().filter(|f| f.vouched(record).is_none()) {
        push(f.addr);
    }
    // remotepairingd takes the first dynamic port at boot, so 49152 is the
    // guess before it has ever been seen (it was, on iOS 27).
    if let Some(h) = host {
        push(SocketAddr::new(h, port.or(last.map(|a| a.port())).unwrap_or(49152)));
    }
    if let Some(a) = last {
        push(a);
    }
    // Another device's, as far as the tag goes; last, in case the tag
    // reading is wrong. Pair-verify settles it either way.
    for f in found.iter().filter(|f| f.vouched(record) == Some(false)) {
        push(f.addr);
    }
    out
}

/// Notes where the phone is on this network (for when Bonjour can't see it
/// later). Run on the cable, where it costs nothing to wait for.
pub async fn remember_addr(record: &RpPairingFile) {
    if let Some(f) = discover(record, None).await.into_iter().find(|f| f.vouched(record) != Some(false)) {
        let _ = std::fs::create_dir_all(state_dir());
        let _ = std::fs::write(last_addr_path(), f.addr.to_string());
        eprintln!("dotmirror: the phone's remotepairing port is {}", f.addr);
    }
}

/// `dotmirror --discover`: what Bonjour sees, and each candidate's
/// RemotePairing greeting (no pairing, nothing shows on the phone).
pub async fn report(record_at: &Path, host: Option<IpAddr>, port: Option<u16>) {
    let record = read_record(record_at);
    println!("record {}: {}", record_at.display(), if record.is_some() { "present" } else { "missing" });
    let probe = record.clone().unwrap_or_else(|| RpPairingFile::generate("dotmirror"));
    for f in discover(&probe, host).await {
        println!("bonjour: {} identifier={:?} authTag={:?} ours={:?}", f.addr, f.identifier, f.auth_tag, record.as_ref().and_then(|r| f.vouched(r)));
    }
    for addr in candidates(&probe, host, port).await {
        let greeting = async {
            let s = dial(addr).await.map_err(|f| f.message())?;
            let mut rpc = RemotePairingClient::new(RpPairingSocket::new(s), &host_name());
            rpc.attempt_pair_verify().await.map_err(|e| format!("{e:?}"))
        };
        match timeout(Duration::from_secs(8), greeting).await {
            Ok(Ok(v)) => println!("{addr}: answers RemotePairing: {v:?}"),
            Ok(Err(e)) => println!("{addr}: {e}"),
            Err(_) => println!("{addr}: no answer"),
        }
    }
}

// ---------------------------------------------------------------------------
// Bonjour, just enough of it: one question for _remotepairing._tcp and the
// answers' SRV (port), TXT (identifier, auth tag) and A (address) records.

/// A _remotepairing._tcp service seen on the network.
#[derive(Debug)]
pub struct Found {
    pub addr: SocketAddr,
    identifier: Option<String>,
    auth_tag: Option<String>,
}

impl Found {
    /// Whether our record's key vouches for this advertisement (it is our
    /// phone), or None if there's nothing to tell by.
    fn vouched(&self, record: &RpPairingFile) -> Option<bool> {
        let irk = record.alt_irk()?;
        Some(PeerDevice::validate_auth_tag(irk, self.identifier.as_deref()?, self.auth_tag.as_deref()?))
    }
}

const MDNS: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

/// A socket on the mDNS port beside avahi's, so the answers, which come to
/// the group on 5353, are let in by the firewall that avahi opened. If the
/// port can't be shared, any port: the phone then answers us directly
/// (legacy unicast), which gets through when no firewall is in the way.
fn mdns_socket() -> io::Result<std::net::UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let shared = || -> io::Result<Socket> {
        let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_reuse_address(true)?;
        let _ = s.set_reuse_port(true);
        s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 5353).into())?;
        s.join_multicast_v4(&MDNS, &Ipv4Addr::UNSPECIFIED)?;
        Ok(s)
    };
    let s = match shared() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("dotmirror: mDNS port busy ({e}); asking from any port");
            let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            s.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into())?;
            s
        }
    };
    let _ = s.set_multicast_ttl_v4(255);
    s.set_nonblocking(true)?;
    Ok(s.into())
}

/// A DNS question for `labels` (one per type).
fn question(labels: &[Vec<u8>], types: &[u16]) -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, types.len() as u8, 0, 0, 0, 0, 0, 0];
    for ty in types {
        for l in labels {
            q.push(l.len() as u8);
            q.extend_from_slice(l);
        }
        q.push(0);
        q.extend_from_slice(&ty.to_be_bytes());
        q.extend_from_slice(&1u16.to_be_bytes());
    }
    q
}

/// A (possibly compressed) name at `pos`: its labels, and where it ends.
fn read_name(msg: &[u8], mut pos: usize) -> Option<(Vec<Vec<u8>>, usize)> {
    let (mut labels, mut end, mut jumps) = (vec![], None, 0);
    loop {
        let len = *msg.get(pos)? as usize;
        if len & 0xC0 == 0xC0 {
            end.get_or_insert(pos + 2);
            jumps += 1;
            if jumps > 32 {
                return None;
            }
            pos = ((len & 0x3F) << 8) | *msg.get(pos + 1)? as usize;
            continue;
        }
        if len == 0 {
            end.get_or_insert(pos + 1);
            break;
        }
        labels.push(msg.get(pos + 1..pos + 1 + len)?.to_vec());
        pos += 1 + len;
    }
    Some((labels, end?))
}

fn key(labels: &[Vec<u8>]) -> String {
    labels.iter().map(|l| String::from_utf8_lossy(l).to_ascii_lowercase()).collect::<Vec<_>>().join(".")
}

#[derive(Default)]
struct Seen {
    /// Service instances, by name: their labels, and who answered for them.
    instances: HashMap<String, (Vec<Vec<u8>>, IpAddr)>,
    srv: HashMap<String, (u16, String)>,
    txt: HashMap<String, HashMap<String, String>>,
    a: HashMap<String, Ipv4Addr>,
}

impl Seen {
    fn take(&mut self, msg: &[u8], from: IpAddr) -> Option<()> {
        let u16_at = |p: usize| -> Option<u16> { Some(u16::from_be_bytes([*msg.get(p)?, *msg.get(p + 1)?])) };
        // Answers only (QR set), never questions (our own among them).
        if msg.len() < 12 || msg[2] & 0x80 == 0 {
            return None;
        }
        let records = u16_at(6)? as usize + u16_at(8)? as usize + u16_at(10)? as usize;
        let mut pos = 12;
        for _ in 0..u16_at(4)? {
            pos = read_name(msg, pos)?.1 + 4;
        }
        let suffix = format!(".{SERVICE}");
        for _ in 0..records {
            let (labels, p) = read_name(msg, pos)?;
            let name = key(&labels);
            let ty = u16_at(p)?;
            let len = u16_at(p + 8)? as usize;
            let rd = p + 10;
            let data = msg.get(rd..rd + len)?;
            pos = rd + len;
            match ty {
                12 if name == SERVICE => {
                    let (inst, _) = read_name(msg, rd)?;
                    self.instances.entry(key(&inst)).or_insert((inst, from));
                }
                33 if name.ends_with(&suffix) && len >= 7 => {
                    let (target, _) = read_name(msg, rd + 6)?;
                    self.srv.insert(name.clone(), (u16_at(rd + 4)?, key(&target)));
                    self.instances.entry(name).or_insert((labels, from));
                }
                16 if name.ends_with(&suffix) => {
                    let mut kv = HashMap::new();
                    let mut i = 0;
                    while i < data.len() {
                        let n = data[i] as usize;
                        let s = String::from_utf8_lossy(data.get(i + 1..i + 1 + n)?);
                        if let Some((k, v)) = s.split_once('=') {
                            kv.insert(k.to_string(), v.to_string());
                        }
                        i += 1 + n;
                    }
                    self.txt.insert(name, kv);
                }
                1 if len == 4 => {
                    self.a.insert(name, Ipv4Addr::new(data[0], data[1], data[2], data[3]));
                }
                _ => {}
            }
        }
        Some(())
    }

    fn found(&self) -> Vec<Found> {
        self.srv
            .iter()
            .map(|(name, (port, target))| {
                // The address the service names (a sleep proxy may answer for
                // a dozing phone, from its own address), else who answered.
                let ip = self.a.get(target).map(|&a| IpAddr::V4(a)).or(self.instances.get(name).map(|i| i.1)).unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
                let txt = self.txt.get(name);
                Found { addr: SocketAddr::new(ip, *port), identifier: txt.and_then(|t| t.get("identifier").cloned()), auth_tag: txt.and_then(|t| t.get("authTag").cloned()) }
            })
            .filter(|f| !f.addr.ip().is_unspecified())
            .collect()
    }
}

/// Asks the network (and `host` directly, if given) for _remotepairing._tcp
/// for up to two seconds; returns early once our phone answers.
pub async fn discover(record: &RpPairingFile, host: Option<IpAddr>) -> Vec<Found> {
    let sock = match mdns_socket().and_then(tokio::net::UdpSocket::from_std) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("dotmirror: mDNS: {e}");
            return vec![];
        }
    };
    let service: Vec<Vec<u8>> = SERVICE.split('.').map(|l| l.as_bytes().to_vec()).collect();
    let ask = question(&service, &[12]);
    let send = |q: Vec<u8>| {
        let sock = &sock;
        async move {
            let _ = sock.send_to(&q, (MDNS, 5353)).await;
            if let Some(IpAddr::V4(h)) = host {
                let _ = sock.send_to(&q, (h, 5353)).await;
            }
        }
    };
    send(ask.clone()).await;
    let start = Instant::now();
    let mut seen = Seen::default();
    let mut buf = vec![0u8; 9000];
    let (mut again, mut followed) = (false, false);
    while start.elapsed() < Duration::from_secs(2) {
        if let Ok(Ok((n, from))) = timeout(Duration::from_millis(200), sock.recv_from(&mut buf)).await {
            let _ = seen.take(&buf[..n], from.ip());
            if seen.found().iter().any(|f| f.vouched(record) == Some(true)) {
                break;
            }
        }
        // Asked once more in case the first went astray, and for SRV and
        // TXT outright if the answers left them out.
        if !again && start.elapsed() > Duration::from_millis(700) {
            again = true;
            send(ask.clone()).await;
        }
        if !followed && start.elapsed() > Duration::from_millis(900) {
            followed = true;
            let missing: Vec<Vec<Vec<u8>>> = seen.instances.iter().filter(|(k, _)| !seen.srv.contains_key(*k)).map(|(_, v)| v.0.clone()).collect();
            for labels in missing {
                send(question(&labels, &[33, 16])).await;
            }
        }
    }
    let found = seen.found();
    if !found.is_empty() {
        eprintln!("dotmirror: Bonjour found {found:?}");
    }
    found
}

// ---------------------------------------------------------------------------

/// The tunnel's TCP connection, as idevice's TLS layer wants it. That layer
/// encrypts a record before writing it, and if the socket says "not now" it
/// keeps the record but is then asked to write the same bytes again, which
/// sends them twice and breaks the tunnel. So writes here never wait: what
/// the socket won't take yet is kept and sent as it allows (on the next
/// write, flush or read; the tunnel flushes after every write and reads all
/// the time).
#[derive(Debug)]
struct Unblocking {
    inner: TcpStream,
    out: Vec<u8>,
    sent: usize,
}

impl Unblocking {
    fn new(inner: TcpStream) -> Self {
        Self { inner, out: vec![], sent: 0 }
    }

    fn drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.sent < self.out.len() {
            match ready!(Pin::new(&mut self.inner).poll_write(cx, &self.out[self.sent..])) {
                Ok(0) => return Poll::Ready(Err(io::ErrorKind::WriteZero.into())),
                Ok(n) => self.sent += n,
                Err(e) => return Poll::Ready(Err(e)),
            }
        }
        self.out.clear();
        self.sent = 0;
        Poll::Ready(Ok(()))
    }
}

impl AsyncRead for Unblocking {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if let Poll::Ready(Err(e)) = this.drain(cx) {
            return Poll::Ready(Err(e));
        }
        Pin::new(&mut this.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for Unblocking {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if let Poll::Ready(Err(e)) = this.drain(cx) {
            return Poll::Ready(Err(e));
        }
        if this.out.is_empty() {
            match Pin::new(&mut this.inner).poll_write(cx, data) {
                Poll::Ready(Ok(n)) => this.out.extend_from_slice(&data[n..]),
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Pending => this.out.extend_from_slice(data),
            }
        } else {
            this.out.extend_from_slice(data);
        }
        Poll::Ready(Ok(data.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.drain(cx))?;
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}
