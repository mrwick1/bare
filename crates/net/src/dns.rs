//! Module 1c: a DNS client. It turns a name like "example.com" into IP addresses.
//!
//! We do not ask the OS. We do every step by hand:
//!
//! 1. "localhost" is always this machine. It never goes to the network.
//! 2. Look in our cache of earlier answers. Each answer says how long we may keep it. The cache comes
//!    first: it is a memory lookup (9 µs), and reading the hosts file is a file read (47 µs).
//! 3. Look in the hosts file, a local list of names and addresses. A name that is already in the cache
//!    keeps its cached address until the TTL ends, even if someone adds it to this file.
//! 4. Ask the DNS server listed by the OS. The question is a small message
//!    sent over UDP (quick, no connection). We ask twice at the same time: once for an IPv4 address
//!    (an "A" record) and once for an IPv6 address (an "AAAA" record). If one family has addresses and the other
//!    is late, we wait a short time for it (twice the first answer time, 50 to 500 ms) and then go on. IPv6 addresses
//!    that this machine has no route to do not count. If a server
//!    is silent for 1 s, we ask the next one too and keep listening to the first. The order of the servers never
//!    changes. A "no such host" of a later server waits until the earlier servers have answered, failed or timed out.
//!    A server that was silent (a whole 5 s, or while a later server answered) gets no 1 s head start for a minute.
//! 5. If the answer is too big for one UDP message, the server says "truncated".
//!    Then we ask again over TCP, which has no size limit.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::{LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

const TYPE_A: u16 = 1; // an IPv4 address
const TYPE_CNAME: u16 = 5; // an alias: "this name is really that name"
const TYPE_AAAA: u16 = 28; // an IPv6 address
const CLASS_IN: u16 = 1; // "Internet". DNS was designed for other networks too.
// glibc waits 5 s for each try (`RES_TIMEOUT`). A local resolver can take more than 2 s on a cold name.
const TIMEOUT: Duration = Duration::from_secs(5);
// How long we keep an answer that has one address family only, because the other one failed or came late.
const PARTIAL_TTL: u32 = 30;
// A silent first server gets this long to answer alone. Then we ask the next server too and keep listening to the first.
const HEDGE: Duration = Duration::from_secs(1);
// When one family has addresses, the other family gets twice the time that the first one took, but at least this long
// (RFC 8305 section 3: "Resolution Delay", 50 ms) and at most `GRACE_MAX`.
const GRACE: Duration = Duration::from_millis(50);
const GRACE_MAX: Duration = Duration::from_millis(500);
// How long we remember that a server was silent.
const SILENT_FOR: Duration = Duration::from_secs(60);
const MAX_ALIASES: usize = 8; // stop alias chains that never end

/// The answer to one question.
#[derive(Debug, PartialEq)]
struct Answer {
    addrs: Vec<IpAddr>,
    alias: Option<String>,
    // The last alias (CNAME) in the answer. We need it when the server gives
    // the alias but not the address.
    ttl: u32,
    // How many seconds we may keep this answer: the smallest TTL of the records we used.
}

type Cache = HashMap<String, (Vec<IpAddr>, Instant)>;

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(|| Mutex::new(HashMap::new()));
// One cache for the whole program: name -> (addresses, time it runs out).
// `static` is a global. JS: a variable at the top of a file.
// `HashMap` is like a JS object used as a lookup table.
// `LazyLock` creates the map the first time it is used.
// `Mutex` is a lock: only one piece of code can use the map at a time. Rust requires it for
// a global that can change, so two parts of the program never change it at once.

/// Find the IP addresses for `host`. IPv4 addresses come first.
pub fn resolve(host: &str) -> Result<Vec<IpAddr>, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![ip]);
        // Already an address, like "127.0.0.1" or "::1". Nothing to look up.
        // `vec![..]` makes a `Vec` from a list. JS: `[ip]`.
    }
    let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    // "example.com." with a final dot is the same name. The dot means "from the root".

    if name == "localhost" || name.ends_with(".localhost") {
        return Ok(vec![IpAddr::V4(Ipv4Addr::LOCALHOST), IpAddr::V6(Ipv6Addr::LOCALHOST)]);
        // These names always mean this machine. Browsers never ask a DNS server about them,
        // so no server can point "localhost" somewhere else.
    }

    if let Some((addrs, expiry)) = CACHE.lock().unwrap().get(&name) {
        // `.lock()` waits until no one else uses the map, then gives it to us.
        // Rust opens the lock again by itself after this `if let`.
        if Instant::now() < *expiry {
            return Ok(addrs.clone());
        }
    }

    let addrs = hosts_lookup(&bare_os::dns::hosts_text(), &name);
    if !addrs.is_empty() {
        return Ok(addrs);
    }

    let mut servers = bare_os::dns::servers();
    if servers.is_empty() {
        servers.push(IpAddr::V4(Ipv4Addr::LOCALHOST));
        // No server known: ask this machine, like other programs do.
    }

    let servers: Vec<SocketAddr> = servers.iter().map(|&ip| SocketAddr::new(ip, 53)).collect();
    let (addrs, ttl) = lookup(&HEALTH, &servers, &name)?;
    CACHE.lock().unwrap().insert(name, (addrs.clone(), Instant::now() + Duration::from_secs(ttl.into())));
    Ok(addrs)
}

/// Ask the servers for the A and AAAA records of `name`. Follow aliases when needed.
///
/// Both questions go out together. When one family has addresses and the other fails or is late by more than `GRACE`, we
/// use the addresses we have (RFC 8305 section 3). Some routers drop AAAA questions. Then the page would wait 10 s for an
/// answer that never comes, although the IPv4 address was there at once.
fn lookup(health: &'static Mutex<Silent>, servers: &[SocketAddr], name: &str) -> Result<(Vec<IpAddr>, u32), String> {
    let mut name = name.to_string();
    for _ in 0..MAX_ALIASES {
        let res = exchange(health, servers, &name);
        let usable = res.iter().any(has_addrs);
        let (mut addrs, mut ttl, mut alias) = (Vec::new(), u32::MAX, None);
        for r in res {
            let answer = match r {
                Ok(Some(answer)) => answer,
                Ok(None) => return Err(format!("no such host: {name}")), // the name does not exist
                Err(_) if usable => {
                    ttl = ttl.min(PARTIAL_TTL); // one family is missing: keep the answer for a short time only
                    continue;
                }
                Err(e) => return Err(e),
            };
            addrs.extend(answer.addrs);
            ttl = ttl.min(answer.ttl);
            alias = alias.or(answer.alias);
        }
        if !addrs.is_empty() {
            return Ok((addrs, ttl));
        }
        match alias {
            Some(target) => name = target,
            // The server gave an alias but no address. Ask again about the alias.
            None => return Err(format!("no addresses for {name}")),
        }
    }
    Err(format!("too many aliases for {name}"))
}

type Res = Result<Option<Answer>, String>;

fn has_addrs(r: &Res) -> bool {
    matches!(r, Ok(Some(a)) if !a.addrs.is_empty())
}

/// Can this machine send to the address? Many networks have no IPv6. When the IPv6 addresses come first there, they are of no use, and the
/// page must wait for the IPv4 ones. `connect` of a UDP socket only looks for a route: it sends nothing.
fn routed(ip: &IpAddr) -> bool {
    ip.is_ipv4() || UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).is_ok_and(|s| s.connect((*ip, 53)).is_ok())
}

const QTYPES: [u16; 2] = [TYPE_A, TYPE_AAAA];

fn qi(qtype: u16) -> usize {
    usize::from(qtype == TYPE_AAAA)
}

/// The servers that sent no packet for a whole `TIMEOUT`, or none while a later server answered. A silent server keeps its place in the order: the first server
/// may know names that the others do not, so an answer of the first server always counts first. We only do not wait `HEDGE`
/// after a silent server for `SILENT_FOR`. The memory belongs to one list of servers. When the list changes, the memory is gone.
struct Silent {
    list: Vec<SocketAddr>,
    until: Vec<(SocketAddr, Instant)>,
}

static HEALTH: Mutex<Silent> = Mutex::new(Silent::new());

impl Silent {
    const fn new() -> Self {
        Silent { list: Vec::new(), until: Vec::new() }
    }

    /// For each of `servers`: is it silent now?
    fn flags(&mut self, servers: &[SocketAddr], now: Instant) -> Vec<bool> {
        if self.list != servers {
            self.list = servers.to_vec();
            self.until.clear();
        }
        self.until.retain(|&(_, end)| end > now);
        servers.iter().map(|s| self.until.iter().any(|(u, _)| u == s)).collect()
    }

    fn mark(&mut self, servers: &[SocketAddr], server: SocketAddr, now: Instant) {
        if self.list == servers {
            self.clear(server);
            self.until.push((server, now + SILENT_FOR));
        }
    }

    fn clear(&mut self, server: SocketAddr) {
        self.until.retain(|&(u, _)| u != server);
    }
}

/// What one round has so far: the result of each question, `[A, AAAA]`.
struct Round {
    res: [Option<Res>; 2],
    errs: [String; 2], // the last error of each question that has no result yet
    start: Instant,
    grace_end: Option<Instant>, // when we stop waiting for the family that is still missing
}

impl Round {
    /// Keep the first valid answer of each question. Give `true` if this one is valid.
    fn take(&mut self, qtype: u16, r: Res) -> bool {
        let i = qi(qtype);
        match r {
            Ok(_) if self.res[i].is_some() => true,
            Ok(answer) => {
                if answer.as_ref().is_some_and(|a| a.addrs.iter().any(routed)) {
                    // The other family gets as long as this one took, twice, but at least 50 ms and at most 500 ms. A resolver
                    // that asks the upstream servers for a cold name answers both families at about the same time.
                    let wait = (self.start.elapsed() * 2).clamp(GRACE, GRACE_MAX);
                    self.grace_end.get_or_insert(Instant::now() + wait);
                }
                self.res[i] = Some(Ok(answer));
                true
            }
            Err(e) => {
                self.errs[i] = e;
                false
            }
        }
    }

    fn broke(&mut self, e: &str) {
        for (res, err) in self.res.iter().zip(&mut self.errs) {
            if res.is_none() {
                *err = e.to_string();
            }
        }
    }

    fn missing(&self) -> Vec<u16> {
        QTYPES.into_iter().filter(|&t| self.res[qi(t)].is_none()).collect()
    }

    /// No need to wait more: all questions have a result, or one family has addresses and its grace time is over.
    fn over(&self) -> bool {
        self.res.iter().all(Option::is_some) || self.grace_end.is_some_and(|g| Instant::now() >= g)
    }
}

/// Ask the servers for `name`. Two rounds, for the questions that have no valid answer.
fn exchange(health: &'static Mutex<Silent>, servers: &[SocketAddr], name: &str) -> [Res; 2] {
    let mut r = Round { res: [None, None], errs: ["no DNS servers".into(), "no DNS servers".into()], start: Instant::now(), grace_end: None };
    for _ in 0..2 {
        for res in &mut r.res {
            if !matches!(res, Some(Ok(_))) {
                *res = None;
            }
        }
        (r.start, r.grace_end) = (Instant::now(), None);
        let marked = if servers.len() > 1 { health.lock().unwrap().flags(servers, r.start) } else { vec![false; servers.len()] };
        round(health, servers, &marked, name, &mut r);
        for (res, err) in r.res.iter_mut().zip(&r.errs) {
            res.get_or_insert_with(|| Err(err.clone()));
        }
        if r.res.iter().flatten().any(has_addrs) || r.res.iter().all(|x| matches!(x, Some(Ok(_)))) {
            break; // an answer we can use, or an answer to each question
        }
    }
    r.res.map(Option::unwrap)
}

/// One round over the servers, in the order of the list, for the questions that have no result yet.
///
/// With one server: one UDP socket, both questions, and we wait `TIMEOUT`. No thread.
///
/// With more servers we hedge. The first server gets `HEDGE` to answer alone, in this thread. Then we ask the next one
/// and keep listening to the first, and so on: a new server each `HEDGE`, or at once when one fails. Each server after the
/// first, and the first after `HEDGE`, is listened to by its own thread. Each server is listened to for `TIMEOUT` at most,
/// so no thread lives longer than that.
///
/// The first valid answer with addresses wins, also when it comes from a later server: that is what the hedge is for. A later
/// server may not know a name that an earlier one knows, so its "no such host" counts only when all earlier servers are
/// finished (they answered, failed or used their `TIMEOUT`). This is the answer that the servers one after the other gave before.
fn round(health: &'static Mutex<Silent>, servers: &[SocketAddr], marked: &[bool], name: &str, r: &mut Round) {
    let Some(&first) = servers.first() else { return };
    let hedge = servers.len() > 1;
    let t0 = Instant::now();
    for t in r.missing() {
        r.errs[qi(t)] = format!("DNS query to {first} failed: timed out");
    }
    let mut done = vec![false]; // for each server asked: no question of it is open (answered, failed or timed out)
    let mut heard = vec![false]; // for each server asked: it sent at least one packet
    let mut pending = None;
    match Try::start(first, name, &r.missing()) {
        Err(e) => {
            r.broke(&e);
            done[0] = true;
            heard[0] = true;
        }
        Ok(mut t) => {
            // A server that was silent a moment ago gets no `HEDGE`: the next one is asked at once.
            let end = t0 + if !hedge { TIMEOUT } else if marked[0] { Duration::ZERO } else { HEDGE };
            loop {
                let stop_at = r.grace_end.map_or(end, |g| g.min(end));
                let Some(left) = stop_at.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) else { break };
                match t.wait(left) {
                    Event::Answer(qtype, res) => {
                        heard[0] = true;
                        let _ = r.take(qtype, res);
                    }
                    Event::Silent => break,
                    Event::Broken(e) => {
                        heard[0] = true;
                        r.broke(&e);
                        t.open.clear();
                    }
                }
                if r.over() || t.open.is_empty() {
                    break;
                }
            }
            if t.open.is_empty() {
                done[0] = true;
            } else {
                pending = Some(t);
            }
        }
    }
    if !hedge || r.over() {
        return;
    }
    let (tx, rx) = mpsc::channel();
    let spawn = |i: usize, t: Try, start: Instant| {
        let (tx, servers) = (tx.clone(), servers.to_vec());
        std::thread::spawn(move || listen(health, &servers, i, t, start, &tx));
    };
    let mut live = 0;
    if let Some(t) = pending {
        live = 1;
        spawn(0, t, t0);
    }
    let (mut next, mut start_next) = (1, true);
    let mut held: Vec<(usize, u16)> = Vec::new(); // "no such host" of a later server, while an earlier server is not finished
    while !r.over() {
        held.retain(|&(i, qtype)| {
            let release = done[..i].iter().all(|&d| d);
            if release {
                r.take(qtype, Ok(None));
            }
            !release
        });
        if live == 0 && next >= servers.len() {
            break;
        }
        if (start_next || live == 0) && next < servers.len() {
            let (i, now) = (next, Instant::now());
            next += 1;
            done.push(false);
            heard.push(false);
            match Try::start(servers[i], name, &r.missing()) {
                Ok(t) => {
                    live += 1;
                    spawn(i, t, now);
                    start_next = marked[i]; // after a silent server we do not wait `HEDGE`
                }
                Err(e) => {
                    r.broke(&e);
                    done[i] = true;
                    start_next = true;
                }
            }
            continue;
        }
        start_next = false;
        let more = next < servers.len();
        let mut wait = if more { HEDGE } else { TIMEOUT + HEDGE };
        if let Some(g) = r.grace_end {
            wait = wait.min(g.saturating_duration_since(Instant::now()));
        }
        match rx.recv_timeout(wait.max(Duration::from_millis(1))) {
            Ok((i, event, finished)) => {
                if finished {
                    live -= 1;
                    done[i] = true;
                    start_next = true;
                }
                match event {
                    Event::Silent => {}
                    Event::Answer(qtype, res) => {
                        heard[i] = true;
                        if res.is_ok() {
                            // This server works. An earlier server that sent nothing yet is written down as silent now, not
                            // only after `TIMEOUT`, so that the next names do not wait `HEDGE` for it. Its own answer clears this.
                            let silent: Vec<_> = (0..i).filter(|&j| !heard[j] && !done[j]).map(|j| servers[j]).collect();
                            if !silent.is_empty() {
                                let (mut h, now) = (health.lock().unwrap(), Instant::now());
                                silent.into_iter().for_each(|s| h.mark(servers, s, now));
                            }
                        }
                        if matches!(res, Ok(None)) && done[..i].contains(&false) {
                            held.push((i, qtype));
                        } else {
                            start_next |= !r.take(qtype, res);
                        }
                    }
                    Event::Broken(e) => {
                        heard[i] = true;
                        r.broke(&e);
                        start_next = true;
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) if more => start_next = true, // the next server gets its turn
            Err(mpsc::RecvTimeoutError::Timeout) if r.grace_end.is_some() => {}
            Err(_) => break,
        }
    }
    if !r.over() {
        // No server is left to wait for: every earlier server is finished.
        for (_, qtype) in held {
            r.take(qtype, Ok(None));
        }
    }
}

/// The thread of one server: pass on what it says until its questions have answers or `TIMEOUT` is over.
/// The last message of a thread has `true`. A server that sends nothing for the whole `TIMEOUT` is marked silent. An answer clears the mark.
fn listen(health: &Mutex<Silent>, servers: &[SocketAddr], i: usize, mut t: Try, start: Instant, tx: &mpsc::Sender<(usize, Event, bool)>) {
    let (end, mut heard) = (start + TIMEOUT, false);
    loop {
        let event = match end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
            Some(left) => t.wait(left),
            None => Event::Silent,
        };
        match &event {
            Event::Silent if !heard => health.lock().unwrap().mark(servers, t.server, Instant::now()),
            Event::Answer(_, Ok(_)) => health.lock().unwrap().clear(t.server),
            _ => {}
        }
        heard |= !matches!(event, Event::Silent);
        let finished = !matches!(event, Event::Answer(..)) || t.open.is_empty();
        if tx.send((i, event, finished)).is_err() || finished {
            return;
        }
    }
}

/// What a server said.
enum Event {
    Answer(u16, Res), // the answer to the question of this type
    Silent,           // nothing in the time we waited
    Broken(String),   // an error of the socket, or a packet that is not the answer to any question
}

/// One question, sent to one server.
struct Query {
    qtype: u16,
    id: u16,
    packet: Vec<u8>,
}

/// Questions to one server over one UDP socket, and the wait for the answers. A truncated answer goes to TCP.
struct Try {
    udp: UdpSocket,
    server: SocketAddr,
    name: String,
    open: Vec<Query>, // the questions without an answer
    seen: Vec<u16>,   // the IDs of the answered questions
    buf: Vec<u8>,
}

impl Try {
    fn start(server: SocketAddr, name: &str, qtypes: &[u16]) -> Result<Try, String> {
        let err = |e: std::io::Error| format!("DNS query to {server} failed: {e}");
        // A small arrow function that turns a network error into our error text.
        let local = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
        let udp = UdpSocket::bind(local).map_err(err)?;
        // Port 0 means "any free port". The OS picks a random one.
        udp.connect(server).map_err(err)?;
        // UDP has no real connection. Here `connect` only means "talk to this server",
        // and ignore messages from anyone else.
        let mut open: Vec<Query> = Vec::new();
        for &qtype in qtypes {
            let id = loop {
                let id = RandomState::new().hash_one(0u8) as u16;
                // A random ID for each question. The answer must carry the same ID.
                // Someone who wants to send us a fake answer must guess it.
                // Rust's standard library has no simple random function, so we borrow the randomness
                // that `HashMap` uses inside. You can read this line as `Math.random()`.
                if open.iter().all(|q| q.id != id) {
                    break id;
                }
            };
            let packet = build_query(id, name, qtype)?;
            udp.send(&packet).map_err(err)?;
            open.push(Query { qtype, id, packet });
        }
        Ok(Try { udp, server, name: name.to_string(), open, seen: Vec::new(), buf: vec![0; 4096] })
    }

    /// Wait up to `limit` for the next answer. A packet with a wrong ID or a wrong question is an error, never an answer.
    /// So a forged packet is no easier to place than with one socket for each question: it needs the port and an ID.
    fn wait(&mut self, limit: Duration) -> Event {
        let server = self.server;
        let err = |e: std::io::Error| format!("DNS query to {server} failed: {e}");
        if let Err(e) = self.udp.set_read_timeout(Some(limit.max(Duration::from_millis(1)))) {
            return Event::Broken(err(e));
        }
        loop {
            let n = match self.udp.recv(&mut self.buf) {
                Ok(n) => n,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Event::Silent,
                Err(e) => return Event::Broken(err(e)),
            };
            let reply = &self.buf[..n];
            let id = reply.get(..2).map(|b| u16::from_be_bytes([b[0], b[1]]));
            let Some(at) = self.open.iter().position(|q| Some(q.id) == id) else {
                if id.is_some_and(|id| self.seen.contains(&id)) {
                    continue; // a second copy of an answer that we have
                }
                return Event::Broken("DNS answer has the wrong ID".to_string());
            };
            let q = self.open.swap_remove(at);
            self.seen.push(q.id);
            let res = if reply.len() > 2 && reply[2] & 0x02 != 0 {
                // The "truncated" flag is on: the answer did not fit. Ask again over TCP.
                query_tcp(server, &q.packet, q.id, &self.name, q.qtype).map_err(err).and_then(|r| r)
            } else {
                parse_response(reply, q.id, &self.name, q.qtype)
            };
            return Event::Answer(q.qtype, res);
        }
    }
}

/// Send one question to one server and read the answer. One try: `TIMEOUT`.
#[cfg(test)]
fn query(server: SocketAddr, name: &str, qtype: u16) -> Res {
    match Try::start(server, name, &[qtype])?.wait(TIMEOUT) {
        Event::Answer(_, res) => res,
        Event::Silent => Err(format!("DNS query to {server} failed: timed out")),
        Event::Broken(e) => Err(e),
    }
}

/// Ask over TCP. TCP is one long stream of bytes, so each message starts with its length.
/// Then the reader knows where the message ends.
fn query_tcp(server: SocketAddr, packet: &[u8], id: u16, name: &str, qtype: u16) -> std::io::Result<Result<Option<Answer>, String>> {
    let mut tcp = TcpStream::connect_timeout(&server, TIMEOUT)?;
    tcp.set_read_timeout(Some(TIMEOUT))?;
    tcp.write_all(&(packet.len() as u16).to_be_bytes())?;
    // `to_be_bytes` turns a number into bytes, biggest part first.
    // Networks always use this order.
    tcp.write_all(packet)?;
    let mut len = [0u8; 2];
    tcp.read_exact(&mut len)?;
    let mut reply = vec![0; u16::from_be_bytes(len).into()];
    tcp.read_exact(&mut reply)?;
    Ok(parse_response(&reply, id, name, qtype))
}

/// Build a question packet.
fn build_query(id: u16, name: &str, qtype: u16) -> Result<Vec<u8>, String> {
    let mut p = Vec::new();
    p.extend(id.to_be_bytes());
    p.extend([0x01, 0x00]);
    // Settings. Only one is on: "please find the full answer for me".
    p.extend([0, 1, 0, 0, 0, 0, 0, 0]);
    // How many items follow: 1 question, and no answers or other records.
    for label in name.split('.') {
        // A name is sent as labels, each with its length first:
        // "example.com" becomes [7]example[3]com[0].
        if label.is_empty() || label.len() > 63 {
            return Err(format!("name cannot be sent to DNS: {name}"));
            // DNS allows at most 63 characters per label. Browsers allow longer labels in
            // URLs, but DNS cannot send them.
        }
        p.push(label.len() as u8);
        p.extend(label.as_bytes());
    }
    p.push(0); // a length of 0 ends the name
    if p.len() - 12 > 255 {
        return Err(format!("name too long for DNS: {name}"));
    }
    p.extend(qtype.to_be_bytes());
    p.extend(CLASS_IN.to_be_bytes());
    Ok(p)
}

/// Read an answer packet. Check that it answers our question, then collect the addresses.
fn parse_response(p: &[u8], id: u16, name: &str, qtype: u16) -> Result<Option<Answer>, String> {
    if read_u16(p, 0)? != id {
        return Err("DNS answer has the wrong ID".to_string());
    }
    let flags = read_u16(p, 2)?;
    if flags & 0x8000 == 0 {
        return Err("DNS packet is not an answer".to_string());
        // One flag says if this is a question or an answer.
    }
    match flags & 0x000F {
        // The result code: 0 is OK, 3 is "no such name", anything else is an error.
        0 => {}
        3 => return Ok(None), // the name does not exist
        code => return Err(format!("DNS server error, code {code}")),
    }
    if read_u16(p, 4)? != 1 {
        return Err("DNS answer must repeat exactly one question".to_string());
    }
    let answer_count = read_u16(p, 6)?;

    let (question, mut pos) = read_name(p, 12)?;
    if !question.eq_ignore_ascii_case(name) || read_u16(p, pos)? != qtype {
        return Err("DNS answer is for a different question".to_string());
        // Another check against fake answers.
    }
    pos += 4; // skip the type and class of the question

    let mut answer = Answer { addrs: Vec::new(), alias: None, ttl: u32::MAX };
    let mut owner = name.to_string();
    // The name whose records we want. An alias record changes it:
    // "www.example.com is example.com" means we now want records for "example.com".
    for _ in 0..answer_count {
        // Each record: name, type, class, how long to keep it, data length, data.
        let (record_name, next) = read_name(p, pos)?;
        let rtype = read_u16(p, next)?;
        let class = read_u16(p, next + 2)?;
        let ttl = read_u32(p, next + 4)?;
        let len = read_u16(p, next + 8)? as usize;
        let start = next + 10;
        let data = p.get(start..start + len).ok_or("DNS packet too short")?;
        pos = start + len;

        if class != CLASS_IN || !record_name.eq_ignore_ascii_case(&owner) {
            continue; // not part of the chain from our question to the address
        }
        match rtype {
            TYPE_A if qtype == TYPE_A && len == 4 => {
                answer.addrs.push(IpAddr::V4(Ipv4Addr::new(data[0], data[1], data[2], data[3])));
            }
            TYPE_AAAA if qtype == TYPE_AAAA && len == 16 => {
                let bytes: [u8; 16] = data.try_into().map_err(|_| "bad AAAA record")?;
                // `try_into` turns the bytes into a list of exactly 16, if the length is right.
                answer.addrs.push(IpAddr::V6(Ipv6Addr::from(bytes)));
            }
            TYPE_CNAME => {
                let (target, _) = read_name(p, start)?;
                owner = target.clone();
                answer.alias = Some(target);
            }
            _ => continue, // a record type we do not need
        }
        answer.ttl = answer.ttl.min(ttl);
    }
    Ok(Some(answer))
}

/// Read a name at `start`. Give the name and the position just after it.
///
/// Names can be shortened: instead of repeating a name, the packet can say "the rest of
/// the name is at position N". This saves space, because one name often appears many times.
fn read_name(p: &[u8], start: usize) -> Result<(String, usize), String> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut end = None; // where the name ends in the packet, after the first pointer
    let mut jumps = 0;
    loop {
        let len = *p.get(pos).ok_or("DNS packet too short")? as usize;
        // `.get(i)` gives `None` past the end, instead of crashing. Every read in this file
        // is checked, because the packet comes from the network and may contain anything.
        if len == 0 {
            return Ok((labels.join("."), end.unwrap_or(pos + 1)));
        } else if len & 0xC0 == 0xC0 {
            end = end.or(Some(pos + 2));
            jumps += 1;
            if jumps > 32 {
                return Err("DNS name has a pointer loop".to_string());
                // A fake packet can point a name at itself. Without this limit we would loop forever.
            }
            pos = (read_u16(p, pos)? & 0x3FFF) as usize;
            // Read the position to jump to.
        } else if len <= 63 {
            let label = p.get(pos + 1..pos + 1 + len).ok_or("DNS packet too short")?;
            labels.push(String::from_utf8_lossy(label).into_owned());
            pos += 1 + len;
        } else {
            return Err("bad DNS label".to_string());
        }
    }
}

fn read_u16(p: &[u8], i: usize) -> Result<u16, String> {
    let b = p.get(i..i + 2).ok_or("DNS packet too short")?;
    Ok(u16::from_be_bytes([b[0], b[1]]))
}

fn read_u32(p: &[u8], i: usize) -> Result<u32, String> {
    let b = p.get(i..i + 4).ok_or("DNS packet too short")?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The addresses for `name` in the text of the hosts file. Each line: address, then names.
fn hosts_lookup(text: &str, name: &str) -> Vec<IpAddr> {
    let mut addrs = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        // Text after "#" is a comment.
        let mut words = line.split_whitespace();
        let Some(ip) = words.next().and_then(|w| w.parse::<IpAddr>().ok()) else {
            continue;
        };
        if words.any(|w| w.eq_ignore_ascii_case(name)) && !addrs.contains(&ip) {
            addrs.push(ip);
        }
    }
    addrs
}

#[cfg(test)]
#[path = "dns_slow_tests.rs"]
mod slow_tests;

#[cfg(test)]
#[path = "dns_no_route_tests.rs"]
mod no_route_tests;

#[cfg(test)]
#[path = "dns_hedge_tests.rs"]
mod hedge_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Build an answer to `question` with the given records, like a server would.
    pub(super) fn reply(question: &[u8], flags: u8, records: &[u8], count: u16) -> Vec<u8> {
        let mut r = question.to_vec();
        r[2] |= 0x80 | flags; // mark it as an answer, plus any extra flags
        r[6..8].copy_from_slice(&count.to_be_bytes()); // the answer count
        r.extend(records);
        r
    }

    /// One record. A name of `0xC0, 12` means "the name at position 12": the question's name.
    pub(super) fn record(name: &[u8], rtype: u16, ttl: u32, data: &[u8]) -> Vec<u8> {
        let mut r = name.to_vec();
        r.extend(rtype.to_be_bytes());
        r.extend(CLASS_IN.to_be_bytes());
        r.extend(ttl.to_be_bytes());
        r.extend((data.len() as u16).to_be_bytes());
        r.extend(data);
        r
    }

    #[test]
    fn builds_query() {
        let q = build_query(0xABCD, "example.com", TYPE_A).unwrap();
        let mut expected = vec![0xAB, 0xCD, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        expected.extend(b"\x07example\x03com\x00\x00\x01\x00\x01");
        // `b"..."` is a byte string. `\x07` is the byte 7: the length of "example".
        assert_eq!(q, expected);
        assert!(build_query(1, &"a".repeat(64), TYPE_A).is_err());
        assert!(build_query(1, "a..b", TYPE_A).is_err());
    }

    #[test]
    fn follows_alias_chain() {
        let q = build_query(7, "www.example.com", TYPE_A).unwrap();
        let mut records = record(&[0xC0, 12], TYPE_CNAME, 600, &[0xC0, 16]);
        // "www.example.com is example.com". Position 16 is "example.com" inside the question.
        records.extend(record(&[0xC0, 16], TYPE_A, 300, &[93, 184, 215, 14]));
        records.extend(record(b"\x05other\x00", TYPE_A, 300, &[6, 6, 6, 6]));
        // A record for a name outside our chain. It must be ignored.
        let answer = parse_response(&reply(&q, 0, &records, 3), 7, "www.example.com", TYPE_A).unwrap();
        assert_eq!(
            answer,
            Some(Answer { addrs: vec!["93.184.215.14".parse().unwrap()], alias: Some("example.com".into()), ttl: 300 })
        );
    }

    #[test]
    fn reads_ipv6_and_not_found() {
        let q = build_query(9, "a.com", TYPE_AAAA).unwrap();
        let ip: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let r = reply(&q, 0, &record(&[0xC0, 12], TYPE_AAAA, 60, &ip.octets()), 1);
        assert_eq!(parse_response(&r, 9, "a.com", TYPE_AAAA).unwrap().unwrap().addrs, vec![IpAddr::V6(ip)]);

        let mut nx = reply(&q, 0, &[], 0);
        nx[3] |= 3; // result code 3: no such name
        assert_eq!(parse_response(&nx, 9, "a.com", TYPE_AAAA), Ok(None));
    }

    #[test]
    fn rejects_bad_answers() {
        let q = build_query(5, "a.com", TYPE_A).unwrap();
        let good = reply(&q, 0, &record(&[0xC0, 12], TYPE_A, 60, &[1, 2, 3, 4]), 1);
        assert!(parse_response(&good, 6, "a.com", TYPE_A).is_err()); // wrong ID
        assert!(parse_response(&good, 5, "b.com", TYPE_A).is_err()); // different question
        assert!(parse_response(&q, 5, "a.com", TYPE_A).is_err()); // a question, not an answer
        for cut in 0..good.len() {
            assert!(parse_response(&good[..cut], 5, "a.com", TYPE_A).is_err());
            // Every shorter packet gives an error, never a crash.
        }
        let looped = reply(&q, 0, &record(&[0xC0, 23], TYPE_A, 60, &[1, 2, 3, 4]), 1);
        // The record starts at position 23 (12 header + 7 name + 4 type and class). Its name
        // is a pointer to position 23: itself, forever.
        assert!(parse_response(&looped, 5, "a.com", TYPE_A).is_err());
    }

    #[test]
    fn reads_hosts() {
        let hosts = "127.0.0.1 localhost\n10.0.0.5  Box box.lan # my server\n::1 box\nbad line\n";
        assert_eq!(hosts_lookup(hosts, "box"), vec!["10.0.0.5".parse::<IpAddr>().unwrap(), "::1".parse().unwrap()]);
        assert!(hosts_lookup(hosts, "lan").is_empty());
    }

    #[test]
    #[ignore = "needs the network"]
    fn resolves_example_com() {
        assert!(!resolve("example.com").unwrap().is_empty());
    }

    #[test]
    fn literals_and_localhost() {
        assert_eq!(resolve("10.1.2.3").unwrap(), vec!["10.1.2.3".parse::<IpAddr>().unwrap()]);
        assert_eq!(resolve("::1").unwrap(), vec!["::1".parse::<IpAddr>().unwrap()]);
        assert_eq!(resolve("app.LOCALHOST.").unwrap().len(), 2);
    }

    #[test]
    fn falls_back_to_tcp() {
        // A fake DNS server on this machine. Over UDP it says "truncated".
        // Over TCP, on the same port, it gives the real answer.
        // The kernel gives a free UDP port. The same TCP port can belong to another socket, for example the client side of a
        // connection of a parallel test. So look for a port that is free for both.
        let (udp, tcp, addr) = (0..100)
            .find_map(|_| {
                let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
                let addr = udp.local_addr().unwrap();
                TcpListener::bind(addr).ok().map(|tcp| (udp, tcp, addr))
            })
            .expect("a port that is free for UDP and TCP");
        let server = std::thread::spawn(move || {
            // `thread::spawn` runs this function at the same time as the rest of the test.
            // `move` gives the function its own `udp` and `tcp`.
            let mut buf = [0u8; 512];
            let (n, from) = udp.recv_from(&mut buf).unwrap();
            udp.send_to(&reply(&buf[..n], 0x02, &[], 0), from).unwrap(); // 0x02: the "truncated" flag

            let (mut s, _) = tcp.accept().unwrap();
            let mut len = [0u8; 2];
            s.read_exact(&mut len).unwrap();
            let mut q = vec![0; u16::from_be_bytes(len).into()];
            s.read_exact(&mut q).unwrap();
            let r = reply(&q, 0, &record(&[0xC0, 12], TYPE_A, 300, &[93, 184, 215, 14]), 1);
            s.write_all(&(r.len() as u16).to_be_bytes()).unwrap();
            s.write_all(&r).unwrap();
        });
        let answer = query(addr, "example.com", TYPE_A).unwrap().unwrap();
        assert_eq!(answer.addrs, vec!["93.184.215.14".parse::<IpAddr>().unwrap()]);
        assert_eq!(answer.ttl, 300);
        // Check first. If the client never used TCP, the server still waits for it,
        // and waiting for the server would hang the test instead of failing it.
        server.join().unwrap();
        // Wait for the fake server to finish.
    }

    #[test]
    fn random_packets_never_crash() {
        // Break a good packet in random ways. Any result is fine, but not a panic or a hang.
        let q = build_query(5, "a.com", TYPE_A).unwrap();
        let good = reply(&q, 0, &record(&[0xC0, 12], TYPE_A, 60, &[1, 2, 3, 4]), 1);
        let mut state = 0x2545F4914F6CDD1Du64;
        let mut next = move || {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            state.wrapping_mul(0x2545F4914F6CDD1D)
        };
        for _ in 0..50_000 {
            let mut p = good.clone();
            for _ in 0..1 + next() % 6 {
                let at = (next() % p.len() as u64) as usize;
                match next() % 4 {
                    0 => p[at] = next() as u8,
                    1 => p[at] = 0xC0,
                    2 => p.truncate(at),
                    _ => p.insert(at, next() as u8),
                }
                if p.is_empty() {
                    break;
                }
            }
            let _ = parse_response(&p, 5, "a.com", TYPE_A);
        }
    }

    #[test]
    fn a_cached_answer_needs_no_network() {
        let ip: IpAddr = "192.0.2.7".parse().unwrap();
        CACHE.lock().unwrap().insert("cached.example.invalid".into(), (vec![ip], Instant::now() + Duration::from_secs(60)));
        assert_eq!(resolve("cached.example.invalid"), Ok(vec![ip]));
        // The name does not exist. Only the cache can answer, so no question went out.
    }
}
