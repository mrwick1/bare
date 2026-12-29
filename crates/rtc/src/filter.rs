//! The address filter. One check for every remote address that reaches `rtc`: packets, remote candidates and server
//! addresses. It stops a page from using WebRTC to reach the local network or a cloud metadata address.

use std::net::IpAddr;

/// What a remote address may be. `Refused` always; `Private` only after the user allows the microphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Public,
    Private,
    Refused,
}

/// The class of `ip`. IPv4-mapped IPv6 addresses get the class of their IPv4 address.
pub fn class(ip: IpAddr) -> Class {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            if a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_multicast()
                || a.is_broadcast()
            {
                Class::Refused
            } else if a.is_private() || (o[0] == 100 && o[1] & 0xc0 == 64) {
                Class::Private
            } else {
                Class::Public
            }
        }
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return class(IpAddr::V4(v4));
            }
            let s = a.segments();
            if a.is_loopback() || a.is_unspecified() || a.is_multicast() || s[0] & 0xffc0 == 0xfe80
            {
                Class::Refused
            } else if s[0] & 0xfe00 == 0xfc00 {
                Class::Private
            } else {
                Class::Public
            }
        }
    }
}

/// The filter of one call thread.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    /// The user allowed the microphone: private addresses pass.
    pub permitted: bool,
    /// Tests only: every address passes, so two peers can talk on loopback.
    pub allow_all: bool,
    /// An explicitly configured local WAV session uses only IPv4 loopback peers.
    pub loopback: bool,
}

impl Filter {
    pub fn allows(&self, ip: IpAddr) -> bool {
        if self.loopback {
            return self.permitted && ip.is_ipv4() && ip.is_loopback();
        }
        self.allow_all
            || match class(ip) {
                Class::Public => true,
                Class::Private => self.permitted,
                Class::Refused => false,
            }
    }
}
