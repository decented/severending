//! Wi-Fi: a host's one UDP socket shared by every phone that talks to it, the beacon that announces the room once a second, and the browser
//! that hears beacons. Nothing here blocks and nothing needs the internet.

use crate::link::{Link, Listener, MAX_PACKET};
use crate::wire::{clean_guest, MAGIC, PROTOCOL};
use crate::{Carrier, Guest, Room};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

pub const BEACON_PORT: u16 = 7717;
const BEACON_MAGIC: &[u8; 4] = b"SEVB";
const BEACON_EVERY: f64 = 1.0;
const ROOM_TTL: Duration = Duration::from_secs(4);
const MAX_ROOMS: usize = 32;
/// A phone has one room, and for a few seconds the one before it. More than this from one address are made up.
const ROOMS_FROM_ONE: usize = 4;
/// Addresses a host socket remembers at once. When there are more, the oldest without a seat is forgotten.
const MAX_PEERS: usize = 64;
/// Packets waiting per address, with a seat and without.
const MAX_WAITING: usize = 128;
const MAX_KNOCKS: usize = 4;
/// Packets taken out of a host's socket at most: what a full one holds (220 to 280 in the usual 212,992 bytes), and that again 120 times a
/// second. Three guests send 200 a second. This only keeps the host's frame short while somebody floods it: all senders share the socket, and
/// from about a full one a frame on the system drops packets, a guest's as well as the flood's.
const MOST_AT_ONCE: f64 = 300.0;
const MOST_PER_SECOND: f64 = 36_000.0;

type Binder = fn(&UdpSocket) -> bool;

static BINDER: RwLock<Option<Binder>> = RwLock::new(None);
/// How soon to try again with a socket that could not be bound.
const BIND_RETRY: Duration = Duration::from_secs(2);
/// A bound socket is bound again this often: a quiet one gets no error to say that its network has gone.
const BIND_AGAIN: Duration = Duration::from_secs(10);
/// Rooms hosted by this process, so that its own browser leaves them out.
static OWN_ROOMS: Mutex<Vec<u64>> = Mutex::new(Vec::new());

/// Called on every socket this crate opens, before its first packet. On Android, bind it to the Wi-Fi network there: otherwise a VPN or mobile
/// data can swallow local packets. The hook says whether it managed: until it does, it is asked again every two seconds.
pub fn set_socket_binder(binder: fn(&UdpSocket) -> bool) {
    *BINDER.write().unwrap_or_else(|e| e.into_inner()) = Some(binder);
}

fn prepare(socket: &UdpSocket) -> io::Result<()> {
    socket.set_nonblocking(true)
}

/// Whether the socket is now where it should be. With no hook there is nowhere else to be.
fn bind(socket: &UdpSocket) -> bool {
    let binder = *BINDER.read().unwrap_or_else(|e| e.into_inner());
    binder.is_none_or(|binder| binder(socket))
}

/// When to ask the binder about one socket.
#[derive(Default)]
struct Binding {
    next: Option<Instant>,
}

impl Binding {
    fn keep(&mut self, socket: &UdpSocket) {
        self.keep_at(Instant::now(), || bind(socket));
    }

    fn keep_at(&mut self, now: Instant, bind: impl FnOnce() -> bool) {
        if self.next.is_none_or(|at| now >= at) {
            self.next = Some(now + if bind() { BIND_AGAIN } else { BIND_RETRY });
        }
    }
}

fn open(port: u16) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?;
    prepare(&socket)?;
    Ok(socket)
}

/// Like [`open`], but several programs on one computer may listen on the same port.
#[cfg(unix)]
fn open_shared(port: u16) -> io::Result<UdpSocket> {
    use std::os::fd::{FromRawFd, OwnedFd};
    // SAFETY: plain socket calls on a descriptor created here and owned from the next line on; every pointer is to a live local.
    let socket = unsafe {
        // Linux and Android close it on exec from the start. Elsewhere that is asked for right after.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        let kind = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC;
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        let kind = libc::SOCK_DGRAM;
        let fd = libc::socket(libc::AF_INET, kind, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let owned = OwnedFd::from_raw_fd(fd);
        #[cfg(not(any(target_os = "linux", target_os = "android")))]
        if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
            return Err(io::Error::last_os_error());
        }
        let on: libc::c_int = 1;
        let on_size = std::mem::size_of_val(&on) as libc::socklen_t;
        if libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            (&raw const on).cast(),
            on_size,
        ) < 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut addr: libc::sockaddr_in = std::mem::zeroed();
        addr.sin_family = libc::AF_INET as libc::sa_family_t;
        addr.sin_port = port.to_be();
        if libc::bind(
            fd,
            (&raw const addr).cast(),
            std::mem::size_of_val(&addr) as libc::socklen_t,
        ) < 0
        {
            return Err(io::Error::last_os_error());
        }
        UdpSocket::from(owned)
    };
    prepare(&socket)?;
    Ok(socket)
}

#[cfg(not(unix))]
fn open_shared(port: u16) -> io::Result<UdpSocket> {
    open(port)
}

// ---------------------------------------------------------------------------------------------------------------------------------- links

/// Oldest first in [`Hub::peers`].
struct Peer {
    /// An address that is forgotten and comes back is another peer, and the link to the old one has no business with it.
    id: u64,
    addr: SocketAddr,
    /// Handed out by [`UdpListener::accept`].
    met: bool,
    seated: bool,
    waiting: VecDeque<Vec<u8>>,
}

struct Hub {
    /// `None` only for a moment while the socket is replaced.
    socket: Option<UdpSocket>,
    binding: Binding,
    local: SocketAddr,
    peers: Vec<Peer>,
    next_id: u64,
    trouble: bool,
    reopened: Instant,
    /// How many packets may be taken out now, and when that was worked out.
    allowed: f64,
    counted: Instant,
}

impl Hub {
    /// Called for every packet a link is asked for, so what one call may do is not enough of a limit.
    fn pump(&mut self) {
        self.reopen_if_broken();
        let now = Instant::now();
        let gained = (now - self.counted).as_secs_f64() * MOST_PER_SECOND;
        self.allowed = (self.allowed + gained).min(MOST_AT_ONCE);
        self.counted = now;
        let Some(socket) = &self.socket else { return };
        self.binding.keep(socket);
        let mut buf = [0; 2048];
        while self.allowed >= 1.0 {
            let (len, from) = match socket.recv_from(&mut buf) {
                Ok(got) => got,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.trouble |= is_lost_network(&e);
                    break;
                }
            };
            self.allowed -= 1.0;
            let packet = &buf[..len];
            if len > MAX_PACKET || packet.first() != Some(&MAGIC) {
                continue;
            }
            let known = self.peers.iter().position(|p| p.addr == from);
            let peer = match known {
                Some(i) => &mut self.peers[i],
                None => meet(&mut self.peers, &mut self.next_id, from),
            };
            let most = if peer.seated { MAX_WAITING } else { MAX_KNOCKS };
            if peer.waiting.len() < most {
                peer.waiting.push_back(packet.to_vec());
            }
        }
    }

    fn peer(&mut self, id: u64) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|p| p.id == id)
    }

    /// When Wi-Fi goes away and comes back, Android leaves old sockets bound to the network that is gone. Open a new one on the same port.
    fn reopen_if_broken(&mut self) {
        if !self.trouble && self.socket.is_some()
            || self.reopened.elapsed() < Duration::from_secs(1)
        {
            return;
        }
        self.reopened = Instant::now();
        self.socket = None;
        match open(self.local.port()) {
            Ok(socket) => {
                self.socket = Some(socket);
                self.binding = Binding::default();
                self.trouble = false;
            }
            Err(e) => log::warn!("cannot reopen the room's socket: {e}"),
        }
    }
}

fn meet<'a>(peers: &'a mut Vec<Peer>, next_id: &mut u64, addr: SocketAddr) -> &'a mut Peer {
    if peers.len() >= MAX_PEERS {
        // Never one with a seat, and there are far fewer seats than places.
        let oldest = peers.iter().position(|p| !p.seated);
        peers.remove(oldest.unwrap_or(0));
    }
    *next_id += 1;
    peers.push(Peer {
        id: *next_id,
        addr,
        met: false,
        seated: false,
        waiting: VecDeque::new(),
    });
    let last = peers.len() - 1;
    &mut peers[last]
}

fn is_lost_network(e: &io::Error) -> bool {
    use io::ErrorKind::*;
    !matches!(
        e.kind(),
        WouldBlock | Interrupted | ConnectionRefused | ConnectionReset
    )
}

type SharedHub = Arc<Mutex<Hub>>;

fn lock(hub: &SharedHub) -> MutexGuard<'_, Hub> {
    hub.lock().unwrap_or_else(|e| e.into_inner())
}

/// The host's socket. Every new address becomes a [`Link`].
pub struct UdpListener(SharedHub);

impl UdpListener {
    pub fn open() -> io::Result<(UdpListener, SocketAddr)> {
        let socket = open(0)?;
        let local = socket.local_addr()?;
        let hub = Hub {
            socket: Some(socket),
            binding: Binding::default(),
            local,
            peers: Vec::new(),
            next_id: 0,
            trouble: false,
            reopened: Instant::now(),
            allowed: MOST_AT_ONCE,
            counted: Instant::now(),
        };
        Ok((UdpListener(Arc::new(Mutex::new(hub))), local))
    }
}

impl Listener for UdpListener {
    fn accept(&mut self) -> Option<Box<dyn Link>> {
        let mut hub = lock(&self.0);
        hub.pump();
        let peer = hub.peers.iter_mut().find(|p| !p.met)?;
        peer.met = true;
        Some(Box::new(UdpPeer {
            hub: self.0.clone(),
            id: peer.id,
            addr: peer.addr,
        }))
    }
}

struct UdpPeer {
    hub: SharedHub,
    id: u64,
    addr: SocketAddr,
}

impl Link for UdpPeer {
    fn send(&mut self, packet: &[u8]) {
        let mut hub = lock(&self.hub);
        if let Some(Err(e)) = hub.socket.as_ref().map(|s| s.send_to(packet, self.addr)) {
            hub.trouble |= is_lost_network(&e);
        }
    }
    fn recv(&mut self) -> Option<Vec<u8>> {
        let mut hub = lock(&self.hub);
        hub.pump();
        hub.peer(self.id)?.waiting.pop_front()
    }
    fn is_open(&self) -> bool {
        lock(&self.hub).peer(self.id).is_some()
    }
    fn device(&self) -> String {
        self.addr.ip().to_string()
    }
    fn seated(&mut self) {
        if let Some(peer) = lock(&self.hub).peer(self.id) {
            peer.seated = true;
        }
    }
}

impl Drop for UdpPeer {
    fn drop(&mut self) {
        lock(&self.hub).peers.retain(|p| p.id != self.id);
    }
}

/// The guest's socket, talking to one host.
struct UdpClient {
    socket: UdpSocket,
    binding: Binding,
    addr: SocketAddr,
    /// Where the host was when it last answered, for the dialler.
    answered: Answered,
}

type Answered = Arc<Mutex<Option<SocketAddr>>>;

impl Link for UdpClient {
    fn send(&mut self, packet: &[u8]) {
        self.binding.keep(&self.socket);
        let _ = self.socket.send(packet);
    }
    fn recv(&mut self) -> Option<Vec<u8>> {
        let mut buf = [0; 2048];
        // An error can be an old bounced packet: look past a few.
        for _ in 0..8 {
            match self.socket.recv(&mut buf) {
                Ok(len) if len <= MAX_PACKET => return Some(buf[..len].to_vec()),
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return None,
                Err(_) => {}
            }
        }
        None
    }
    fn is_open(&self) -> bool {
        true
    }
    fn confirmed(&mut self) {
        *self.answered.lock().unwrap_or_else(|e| e.into_inner()) = Some(self.addr);
    }
}

fn dial(addr: SocketAddr, answered: Answered) -> io::Result<UdpClient> {
    let socket = open(0)?;
    let mut binding = Binding::default();
    // Bound before it is connected, so that the route is chosen on the right network.
    binding.keep(&socket);
    socket.connect(addr)?;
    Ok(UdpClient {
        socket,
        binding,
        addr,
        answered,
    })
}

/// How long only the address that last worked is tried. Anybody can send a beacon with the room's number on it.
const LAST_GOOD_FIRST: Duration = Duration::from_secs(4);
/// A dialler not asked for this long was not in the middle of anything.
const NEW_EPISODE: Duration = Duration::from_secs(8);

/// Which address to dial next.
struct Route {
    good: SocketAddr,
    /// When this round of dialling began, and when it was last asked.
    episode: Option<(Instant, Instant)>,
}

impl Route {
    fn answered(&mut self, addr: SocketAddr) {
        self.good = addr;
        self.episode = None;
    }

    /// `moved` is where a beacon says the room is now.
    fn pick(&mut self, now: Instant, moved: Option<SocketAddr>) -> SocketAddr {
        let since = match self.episode {
            Some((since, asked)) if now - asked < NEW_EPISODE => since,
            _ => now,
        };
        self.episode = Some((since, now));
        match moved {
            Some(moved) if now - since >= LAST_GOOD_FIRST => moved,
            _ => self.good,
        }
    }
}

/// Dials a room, and dials it again after a dropout: a fresh socket each time. The address that last answered is tried first; after four
/// seconds without an answer, the one the room's beacon gives.
pub fn dialler(room: &Room) -> Box<dyn FnMut() -> Option<Box<dyn Link>> + Send> {
    let mut target = parse_id(&room.id).map(|(addr, id)| {
        let route = Route {
            good: addr,
            episode: None,
        };
        (route, id)
    });
    let mut browser: Option<WifiBrowser> = None;
    let answered = Answered::default();
    Box::new(move || {
        let (route, id) = target.as_mut()?;
        if let Some(addr) = answered.lock().unwrap_or_else(|e| e.into_inner()).take() {
            route.answered(addr);
        }
        // Listen from the start: beacons come once a second, and are wanted a few seconds from now.
        if browser.is_none() && id.is_some() {
            browser = WifiBrowser::new().ok();
        }
        let moved = browser.as_mut().and_then(|browser| {
            browser.listen();
            browser
                .rooms
                .iter()
                .find(|r| Some(r.id) == *id)
                .map(|r| r.addr)
        });
        let addr = route.pick(Instant::now(), moved);
        match dial(addr, answered.clone()) {
            Ok(link) => Some(Box::new(link) as Box<dyn Link>),
            Err(e) => {
                log::warn!("cannot reach {addr}: {e}");
                None
            }
        }
    })
}

fn room_id(addr: SocketAddr, id: u64) -> String {
    format!("{addr}/{id:016x}")
}

fn parse_id(id: &str) -> Option<(SocketAddr, Option<u64>)> {
    let (addr, room) = id.split_once('/').map_or((id, None), |(a, r)| (a, Some(r)));
    let room = match room {
        Some(r) => Some(u64::from_str_radix(r, 16).ok()?),
        None => None,
    };
    Some((addr.parse().ok()?, room))
}

impl Room {
    /// A room at a known address, for joining without discovery.
    pub fn at(addr: SocketAddr) -> Room {
        let host = Guest {
            name: addr.to_string(),
            crest: 0,
        };
        Room {
            id: addr.to_string(),
            host,
            players: 1,
            max_players: sev_sim::MAX_PLAYERS as u8,
            playing: false,
            carrier: Carrier::Wifi,
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------- interfaces

struct Iface {
    name: String,
    ip: Ipv4Addr,
    broadcast: Option<Ipv4Addr>,
}

/// Tunnels and mobile data: never local, whatever address they carry.
const NOT_LOCAL: [&str; 19] = [
    "tun",
    "tap",
    "ppp",
    "ipsec",
    "wg",
    "utun",
    "vpn",
    "tailscale",
    "zt",
    "nordlynx",
    "proton",
    "mullvad",
    "rmnet",
    "ccmni",
    "pdp",
    "v4-",
    "wwan",
    "seth",
    "ccinet",
];

fn is_local(i: &Iface) -> bool {
    let name = i.name.to_ascii_lowercase();
    !NOT_LOCAL.iter().any(|p| name.starts_with(p))
        && !i.ip.is_loopback()
        && !i.ip.is_link_local()
        && !i.ip.is_unspecified()
}

fn local_interfaces() -> Vec<Iface> {
    let all = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => Some(Iface {
                name: i.name,
                ip: v4.ip,
                broadcast: v4.broadcast,
            }),
            _ => None,
        });
    all.filter(is_local).collect()
}

fn beacon_targets(interfaces: &[Iface], port: u16) -> Vec<SocketAddrV4> {
    let mut ips = vec![Ipv4Addr::new(127, 255, 255, 255)];
    for ip in interfaces.iter().filter_map(|i| i.broadcast) {
        if !ips.contains(&ip) {
            ips.push(ip);
        }
    }
    ips.into_iter()
        .map(|ip| SocketAddrV4::new(ip, port))
        .collect()
}

/// The address to show for a socket bound to everything: Wi-Fi and Ethernet names first.
pub fn best_address(bound: SocketAddr) -> SocketAddr {
    let wired = |i: &Iface| ["wl", "eth", "en"].iter().any(|p| i.name.starts_with(p));
    let mut interfaces = local_interfaces();
    interfaces.sort_by_key(|i| (!wired(i), !i.ip.is_private()));
    let ip = interfaces.first().map_or(Ipv4Addr::LOCALHOST, |i| i.ip);
    SocketAddr::new(IpAddr::V4(ip), bound.port())
}

// ---------------------------------------------------------------------------------------------------------------------------------- beacons

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct BeaconInfo {
    room: u64,
    port: u16,
    host: Guest,
    players: u8,
    max_players: u8,
    playing: bool,
}

fn write_beacon(info: &BeaconInfo) -> Vec<u8> {
    let mut out = BEACON_MAGIC.to_vec();
    out.push(PROTOCOL);
    postcard::to_extend(info, out).unwrap_or_default()
}

fn read_beacon(bytes: &[u8]) -> Option<BeaconInfo> {
    let (&version, body) = bytes.strip_prefix(BEACON_MAGIC)?.split_first()?;
    if version != PROTOCOL || body.len() > 128 {
        return None;
    }
    let info: BeaconInfo = postcard::from_bytes(body).ok()?;
    Some(BeaconInfo {
        host: clean_guest(&info.host),
        ..info
    })
}

/// A room, but one whose phone has another version of the game. Nothing but that is known of it: what follows may mean anything.
fn is_of_another_version(bytes: &[u8]) -> bool {
    let rest = bytes.strip_prefix(BEACON_MAGIC);
    let rest = rest.and_then(|r| r.split_first());
    rest.is_some_and(|(version, body)| *version != PROTOCOL && (1..=128).contains(&body.len()))
}

/// Announces a room once a second until dropped.
pub struct Beacon {
    room: u64,
    room_port: u16,
    beacon_port: u16,
    socket: Option<UdpSocket>,
    targets: Vec<SocketAddrV4>,
    next: f64,
    refresh: f64,
}

impl Beacon {
    pub fn new(room: u64, room_port: u16, beacon_port: u16) -> Beacon {
        OWN_ROOMS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(room);
        Beacon {
            room,
            room_port,
            beacon_port,
            socket: None,
            targets: Vec::new(),
            next: 0.0,
            refresh: 0.0,
        }
    }

    /// Send if it is time to. `now` is the session's own clock.
    pub fn tick(
        &mut self,
        now: f64,
        host: &Guest,
        (players, max_players): (u8, u8),
        playing: bool,
    ) {
        if now < self.next {
            return;
        }
        self.next = now + BEACON_EVERY;
        if now >= self.refresh {
            // Interfaces come and go. A new socket too, in case the old one belongs to a network that has gone.
            self.refresh = now + 5.0;
            self.targets = beacon_targets(&local_interfaces(), self.beacon_port);
            self.socket = open(0).and_then(|s| s.set_broadcast(true).map(|_| s)).ok();
            if !self.socket.as_ref().is_some_and(bind) {
                self.refresh = now + BIND_RETRY.as_secs_f64();
            }
        }
        let info = BeaconInfo {
            room: self.room,
            port: self.room_port,
            host: host.clone(),
            players,
            max_players,
            playing,
        };
        let bytes = write_beacon(&info);
        let Some(socket) = &self.socket else { return };
        let sent = self
            .targets
            .iter()
            .filter(|t| socket.send_to(&bytes, t).is_ok())
            .count();
        if sent < self.targets.len() {
            self.refresh = now;
        }
    }
}

impl Drop for Beacon {
    fn drop(&mut self) {
        OWN_ROOMS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|&r| r != self.room);
    }
}

struct Heard {
    id: u64,
    addr: SocketAddr,
    room: Room,
    at: Instant,
}

/// Lists the rooms on this network. Call [`WifiBrowser::poll`] while the Join screen is open.
pub struct WifiBrowser {
    socket: UdpSocket,
    binding: Binding,
    port: u16,
    trouble: bool,
    rooms: Vec<Heard>,
    /// When a room of another version was heard last.
    other: Option<Instant>,
}

impl WifiBrowser {
    pub fn new() -> io::Result<WifiBrowser> {
        WifiBrowser::on_port(BEACON_PORT)
    }

    /// Listen on another port, so tests do not meet a real game.
    #[doc(hidden)]
    pub fn on_port(port: u16) -> io::Result<WifiBrowser> {
        Ok(WifiBrowser {
            socket: open_shared(port)?,
            binding: Binding::default(),
            port,
            trouble: false,
            rooms: Vec::new(),
            other: None,
        })
    }

    /// Rooms heard in the last four seconds, by name. Rooms hosted by this program are left out.
    pub fn poll(&mut self) -> Vec<Room> {
        self.listen();
        self.rooms.iter().map(|r| r.room.clone()).collect()
    }

    /// A room of another version is near: one was heard in the last four seconds, up to the last [`WifiBrowser::poll`]. It is not in the list, as
    /// nobody here can join it, and whoever looks for it wants to know why.
    pub fn another_version_is_near(&self) -> bool {
        self.other.is_some_and(|at| at.elapsed() < ROOM_TTL)
    }

    fn listen(&mut self) {
        if self.trouble {
            match open_shared(self.port) {
                Ok(socket) => {
                    (self.socket, self.binding, self.trouble) = (socket, Binding::default(), false)
                }
                Err(e) => log::debug!("cannot listen for rooms: {e}"),
            }
        }
        self.binding.keep(&self.socket);
        self.rooms.retain(|r| r.at.elapsed() < ROOM_TTL);
        let mut buf = [0; 512];
        for _ in 0..256 {
            let (len, from) = match self.socket.recv_from(&mut buf) {
                Ok(got) => got,
                Err(e) => {
                    self.trouble |= is_lost_network(&e);
                    break;
                }
            };
            if let Some(info) = read_beacon(&buf[..len]) {
                self.heard(info, from);
            } else if is_of_another_version(&buf[..len]) {
                self.other = Some(Instant::now());
            }
        }
        self.rooms
            .sort_by(|a, b| (&a.room.host.name, a.id).cmp(&(&b.room.host.name, b.id)));
    }

    fn heard(&mut self, info: BeaconInfo, from: SocketAddr) {
        if OWN_ROOMS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&info.room)
        {
            return;
        }
        // The packet's own source is where the host really is.
        let addr = SocketAddr::new(from.ip(), info.port);
        let room = Room {
            id: room_id(addr, info.room),
            host: info.host,
            players: info.players,
            max_players: info.max_players,
            playing: info.playing,
            carrier: Carrier::Wifi,
        };
        let heard = Heard {
            id: info.room,
            addr,
            room,
            at: Instant::now(),
        };
        let same = |r: &&Heard| r.addr.ip() == addr.ip();
        let room_left =
            self.rooms.len() < MAX_ROOMS && self.rooms.iter().filter(same).count() < ROOMS_FROM_ONE;
        match self.rooms.iter_mut().find(|r| r.id == heard.id) {
            // Heard over two interfaces: the first address keeps the room until it falls silent.
            Some(known) if known.addr == heard.addr => *known = heard,
            Some(_) => {}
            None if room_left => self.rooms.push(heard),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(room: u64) -> BeaconInfo {
        BeaconInfo {
            room,
            port: 4321,
            host: Guest {
                name: "Otter".into(),
                crest: 2,
            },
            players: 1,
            max_players: 2,
            playing: true,
        }
    }

    /// A host's socket, and another that sends it this many small packets.
    fn sent_to_a_hub(packets: usize) -> (UdpListener, UdpSocket) {
        let (listener, addr) = UdpListener::open().unwrap();
        let from = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        for _ in 0..packets {
            let to = (Ipv4Addr::LOCALHOST, addr.port());
            from.send_to(&[MAGIC, PROTOCOL, 1, 1, 1, 1], to).unwrap();
        }
        (listener, from)
    }

    /// Takes one more packet out of the socket itself, past the hub.
    fn one_is_left(hub: &Hub) -> bool {
        let socket = hub.socket.as_ref().unwrap();
        socket.recv_from(&mut [0; 2048]).is_ok()
    }

    #[test]
    fn a_host_reads_a_full_socket_and_then_no_more_than_its_ration() {
        // Whatever a full one holds here is read at one go.
        let (listener, _from) = sent_to_a_hub(2000);
        let mut hub = lock(&listener.0);
        hub.pump();
        assert!(hub.allowed >= 1.0, "less than a full one");
        assert!(!one_is_left(&hub));

        let (listener, _from) = sent_to_a_hub(250);
        let mut hub = lock(&listener.0);
        hub.allowed = 20.0;
        hub.counted = Instant::now() + Duration::from_secs(60);
        // However often it is asked within a frame.
        (0..50).for_each(|_| hub.pump());
        let mut left = 0;
        while one_is_left(&hub) {
            left += 1;
        }
        // The later pumps are given the time that has passed since, so a few more.
        assert!((1..=230).contains(&left), "{left} left");
    }

    #[test]
    fn the_oldest_stranger_is_forgotten_and_never_a_guest() {
        let (mut peers, mut next_id) = (Vec::new(), 0);
        let at = |port: u16| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        for port in 1..=3 {
            meet(&mut peers, &mut next_id, at(port)).seated = port != 2;
        }
        for port in 100..100 + 3 * MAX_PEERS as u16 {
            meet(&mut peers, &mut next_id, at(port));
            assert!(peers.len() <= MAX_PEERS);
        }
        let ports: Vec<u16> = peers.iter().map(|p| p.addr.port()).collect();
        assert_eq!(ports[..2], [1, 3]);
        assert_eq!(ports.last(), Some(&(99 + 3 * MAX_PEERS as u16)));
        assert_eq!(ports[2], 100 + 2 * MAX_PEERS as u16 + 2);
    }

    #[test]
    fn an_address_that_was_forgotten_and_comes_back_starts_afresh() {
        let (mut listener, from) = sent_to_a_hub(1);
        let to = (Ipv4Addr::LOCALHOST, lock(&listener.0).local.port());
        let mut old = listener.accept().unwrap();
        assert!(old.is_open() && old.recv().is_some());
        for port in 1..=MAX_PEERS as u16 {
            let hub = &mut *lock(&listener.0);
            let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            meet(&mut hub.peers, &mut hub.next_id, at).met = true;
        }
        assert!(!old.is_open());
        from.send_to(&[MAGIC, 7], to).unwrap();
        let mut new = listener.accept().unwrap();
        new.seated();
        // The old link has no business with it any more.
        assert_eq!(old.recv(), None);
        drop(old);
        assert!(new.is_open());
        assert_eq!(new.recv().unwrap(), [MAGIC, 7]);
    }

    #[test]
    fn beacons_round_trip_and_junk_is_ignored() {
        let bytes = write_beacon(&info(5));
        assert_eq!(read_beacon(&bytes), Some(info(5)));
        for cut in 0..bytes.len() {
            assert_eq!(read_beacon(&bytes[..cut]), None);
        }
        let mut other_version = bytes.clone();
        other_version[4] += 1;
        assert_eq!(read_beacon(&other_version), None);
    }

    #[test]
    fn beacons_keep_off_tunnels_and_mobile_data() {
        let iface = |name: &str, ip: [u8; 4]| Iface {
            name: name.into(),
            ip: ip.into(),
            broadcast: Some(Ipv4Addr::new(ip[0], ip[1], ip[2], 255)),
        };
        let all = [
            iface("lo", [127, 0, 0, 1]),
            iface("tun0", [10, 8, 0, 2]),
            iface("rmnet_data1", [100, 72, 3, 9]),
            iface("wlan0", [192, 168, 1, 23]),
            iface("wlan0", [192, 168, 1, 24]),
        ];
        let local: Vec<Iface> = all.into_iter().filter(is_local).collect();
        let targets: Vec<String> = beacon_targets(&local, 9)
            .iter()
            .map(|t| t.to_string())
            .collect();
        assert_eq!(targets, ["127.255.255.255:9", "192.168.1.255:9"]);
    }

    #[test]
    fn a_socket_that_cannot_be_bound_is_tried_again_every_two_seconds() {
        let (mut binding, start) = (Binding::default(), Instant::now());
        let mut tries = Vec::new();
        // Wi-Fi comes back after five seconds.
        for tenth in 0..200 {
            binding.keep_at(start + Duration::from_millis(100 * tenth), || {
                tries.push(tenth);
                tenth >= 50
            });
        }
        assert_eq!(tries, [0, 20, 40, 60, 160]);
    }

    #[test]
    fn the_address_that_worked_is_tried_for_four_seconds_before_a_beacons() {
        let good: SocketAddr = "192.168.1.5:4000".parse().unwrap();
        let other: SocketAddr = "192.168.1.66:4000".parse().unwrap();
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut route = Route {
            good,
            episode: None,
        };
        assert_eq!(route.pick(at(0), Some(other)), good);
        assert_eq!(route.pick(at(3), Some(other)), good);
        assert_eq!(route.pick(at(6), Some(other)), other);
        assert_eq!(route.pick(at(9), None), good, "with no beacon, still");
        route.answered(other);
        assert_eq!(route.pick(at(30), Some(good)), other, "a new round");
        assert_eq!(route.pick(at(34), Some(good)), good);
        assert_eq!(route.pick(at(90), Some(good)), other, "and after a rest");
    }

    #[test]
    fn room_ids_carry_the_address() {
        let addr: SocketAddr = "192.168.1.5:4000".parse().unwrap();
        assert_eq!(parse_id(&room_id(addr, 0xabc)), Some((addr, Some(0xabc))));
        assert_eq!(parse_id(&Room::at(addr).id), Some((addr, None)));
        for bad in ["", "/", "bluetooth", "1.2.3.4", "1.2.3.4:5/xyz"] {
            assert_eq!(parse_id(bad), None);
        }
    }

    #[test]
    fn a_room_not_heard_for_four_seconds_is_dropped() {
        let port = 10_000 + u16::from_le_bytes(crate::wire::random()) % 10_000;
        let mut browser = WifiBrowser::on_port(port).unwrap();
        let from = "192.168.1.5:999".parse().unwrap();
        browser.heard(info(1), from);
        browser.heard(info(2), from);
        assert_eq!(browser.poll().len(), 2);
        browser.rooms[0].at -= ROOM_TTL;
        let left = browser.poll();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, "192.168.1.5:4321/0000000000000002");
    }

    /// Whoever looks for the room of a phone with an older game finds none, and is told that there is one.
    #[test]
    fn a_room_of_another_version_is_near_but_not_listed() {
        let port = 30_000 + u16::from_le_bytes(crate::wire::random()) % 10_000;
        let mut browser = WifiBrowser::on_port(port).unwrap();
        let socket = open(0).unwrap();
        let mut hear = |bytes: &[u8]| {
            socket.send_to(bytes, (Ipv4Addr::LOCALHOST, port)).unwrap();
            let start = Instant::now();
            // Normally at once. Until something has come in there is nothing to look at.
            let mut buf = [0; 1];
            while browser.socket.peek_from(&mut buf).is_err()
                && start.elapsed() < Duration::from_secs(5)
            {
                std::thread::sleep(Duration::from_millis(1));
            }
            let listed = browser.poll().len();
            let near = browser.another_version_is_near();
            browser.other = None;
            browser.rooms.clear();
            (listed, near)
        };
        let ours = write_beacon(&info(3));
        assert_eq!(hear(&ours), (1, false));
        let mut older = ours.clone();
        older[BEACON_MAGIC.len()] = PROTOCOL - 1;
        assert_eq!(hear(&older), (0, true));
        // A newer one may say things that nobody here has heard of.
        let newer = [&BEACON_MAGIC[..], &[PROTOCOL + 1], &[0xff; 60]].concat();
        assert_eq!(hear(&newer), (0, true));
        assert_eq!(hear(b"something else altogether"), (0, false));
        assert_eq!(hear(&ours[..BEACON_MAGIC.len()]), (0, false));
        assert_eq!(hear(&[&older[..], &[0; 200]].concat()), (0, false));

        browser.other = Some(Instant::now());
        assert!(browser.another_version_is_near());
        browser.other = Some(Instant::now() - ROOM_TTL);
        assert!(!browser.another_version_is_near());
    }

    #[test]
    fn two_browsers_share_the_port_and_both_hear_the_room() {
        let port = 20_000 + u16::from_le_bytes(crate::wire::random()) % 10_000;
        let (mut a, mut b) = (
            WifiBrowser::on_port(port).unwrap(),
            WifiBrowser::on_port(port).unwrap(),
        );
        // Straight from a socket: a `Beacon` in this process would count as our own room and be left out.
        let socket = open(0).unwrap();
        socket.set_broadcast(true).unwrap();
        let (_ours, start) = (Beacon::new(8, 1, port), Instant::now());
        let (mut heard_a, mut heard_b) = (Vec::new(), Vec::new());
        // Normally a few milliseconds. The long limit is only for a computer busy with something else.
        while (heard_a.is_empty() || heard_b.is_empty())
            && start.elapsed() < Duration::from_secs(30)
        {
            for t in beacon_targets(&[], port) {
                socket.send_to(&write_beacon(&info(8)), t).unwrap();
                socket.send_to(&write_beacon(&info(7)), t).unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
            (heard_a, heard_b) = (a.poll(), b.poll());
        }
        assert_eq!((heard_a.len(), heard_b.len()), (1, 1));
        assert_eq!(heard_a[0].id, "127.0.0.1:4321/0000000000000007");
        assert_eq!(heard_a[0].host.name, "Otter");
    }
}
