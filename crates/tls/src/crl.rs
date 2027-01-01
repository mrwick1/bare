//! Certificate revocation lists (RFC 5280 section 5).
//!
//! [`parse`] reads one DER `CertificateList`, checks it, and keeps only the sorted revoked
//! serials. Checks: the CRL issuer name is byte-equal to the issuer certificate's subject; the
//! issuer has keyUsage cRLSign if keyUsage is present; the signature verifies with the
//! issuer's key; `now` is not after nextUpdate; an issuingDistributionPoint names the URL the
//! CRL came from and is not indirect, partial by reason, or for CA certificates only.
//! An unknown critical extension, a delta CRL and a critical entry extension fail.
//!
//! [`distribution_point`] gives the first `http://` URL of a certificate's
//! cRLDistributionPoints that covers all reasons and has no cRLIssuer.

use crate::der::{self, Reader, Tlv};
use crate::verify;
use crate::x509::{self, Certificate, KU_CRL_SIGN};

pub const MAX_CRL_LEN: usize = 16 << 20;

const OID_CRL_DP: &[u8] = &[0x55, 0x1d, 0x1f];
const OID_IDP: &[u8] = &[0x55, 0x1d, 0x1c];
/// Non-critical CRL extensions that need no action here: CRL number, AKI.
const OID_CRL_NUMBER: &[u8] = &[0x55, 0x1d, 0x14];
const OID_AKI: &[u8] = &[0x55, 0x1d, 0x23];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Der(der::Error),
    Cert(x509::Error),
    TooLarge,
    Version,
    /// The issuer certificate did not issue this CRL, or may not sign CRLs.
    Issuer,
    /// The issuingDistributionPoint does not name the URL, or limits the scope.
    Shard,
    /// No nextUpdate, or `now` is after it.
    Stale,
    /// A critical extension or a signature algorithm that is not implemented.
    Unsupported,
    BadSignature,
}

impl From<der::Error> for Error {
    fn from(e: der::Error) -> Self {
        Error::Der(e)
    }
}

impl From<x509::Error> for Error {
    fn from(e: x509::Error) -> Self {
        Error::Cert(e)
    }
}

/// The revoked serials of one CRL.
pub struct Crl {
    pub this_update: i64,
    pub next_update: i64,
    /// Serial magnitudes, right-aligned and zero-padded to 20 octets, sorted. Fixed width
    /// makes byte order equal to number order.
    serials: Vec<[u8; 20]>,
}

impl Crl {
    pub fn len(&self) -> usize {
        self.serials.len()
    }

    pub fn is_empty(&self) -> bool {
        self.serials.is_empty()
    }

    /// `serial` is a positive INTEGER magnitude, as in [`Certificate::serial`].
    pub fn is_revoked(&self, serial: &[u8]) -> bool {
        pad(serial).is_some_and(|k| self.serials.binary_search(&k).is_ok())
    }
}

fn pad(serial: &[u8]) -> Option<[u8; 20]> {
    let mut k = [0u8; 20];
    k.get_mut(20usize.checked_sub(serial.len())?..)?.copy_from_slice(serial);
    Some(k)
}

/// Parse and check the CRL at `url`, issued by `issuer`, at Unix time `now`.
pub fn parse(der: &[u8], issuer: &Certificate<'_>, url: &str, now: i64) -> Result<Crl, Error> {
    if der.len() > MAX_CRL_LEN {
        return Err(Error::TooLarge);
    }
    let mut top = Reader::new(der);
    let list = top.read_tag(der::SEQUENCE)?;
    top.finish()?;
    let mut r = Reader::new(list.content);
    let tbs = r.read_tag(der::SEQUENCE)?;
    let outer = r.read_tag(der::SEQUENCE)?;
    let (unused, signature) = der::bit_string(r.read_tag(der::BIT_STRING)?.content)?;
    r.finish()?;
    if unused != 0 {
        return Err(Error::Der(der::Error::BadBitString));
    }

    let mut t = Reader::new(tbs.content);
    if let Some(v) = t.read_opt(der::INTEGER)? {
        if v.content != [1] {
            return Err(Error::Version);
        }
    }
    let inner = t.read_tag(der::SEQUENCE)?;
    if inner.full != outer.full {
        return Err(Error::Cert(x509::Error::AlgorithmMismatch));
    }
    let alg = x509::sig_alg(outer)?;
    let name = t.read_tag(der::SEQUENCE)?;
    x509::check_name(name)?;
    if name.full != issuer.subject || issuer.extensions.key_usage.is_some_and(|k| k.bits & KU_CRL_SIGN == 0) {
        return Err(Error::Issuer);
    }
    match verify::check_signed(tbs.full, alg, signature, issuer.public_key) {
        Ok(()) => {}
        Err(verify::Error::UnsupportedAlgorithm | verify::Error::BadKey) => return Err(Error::Unsupported),
        Err(_) => return Err(Error::BadSignature),
    }

    let this_update = x509::time(t.read()?, false)?.0;
    let next_update = match t.peek_tag() {
        Some(der::UTC_TIME | der::GENERALIZED_TIME) => x509::time(t.read()?, false)?.0,
        _ => return Err(Error::Stale),
    };
    if now > next_update {
        return Err(Error::Stale);
    }
    let mut serials = Vec::new();
    if let Some(revoked) = t.read_opt(der::SEQUENCE)? {
        let mut e = Reader::new(revoked.content);
        while !e.is_empty() {
            let mut entry = Reader::new(e.read_tag(der::SEQUENCE)?.content);
            let serial = der::unsigned(entry.read_tag(der::INTEGER)?.content)?;
            x509::time(entry.read()?, false)?;
            if let Some(exts) = entry.read_opt(der::SEQUENCE)? {
                if extensions(exts.content)?.any(|x| x.critical) {
                    return Err(Error::Unsupported);
                }
            }
            entry.finish()?;
            serials.push(pad(serial).ok_or(Error::Cert(x509::Error::Serial))?);
        }
    }
    if let Some(e) = t.read_opt(0xa0)? {
        let mut er = Reader::new(e.content);
        let seq = er.read_tag(der::SEQUENCE)?;
        er.finish()?;
        for x in extensions(seq.content)? {
            match x.oid {
                OID_IDP => check_idp(x.value, url)?,
                OID_CRL_NUMBER | OID_AKI => {}
                _ if x.critical => return Err(Error::Unsupported),
                _ => {}
            }
        }
    }
    t.finish()?;
    serials.sort_unstable();
    Ok(Crl { this_update, next_update, serials })
}

/// All extensions of a SEQUENCE OF Extension, checked before any is used.
fn extensions(raw: &[u8]) -> Result<impl Iterator<Item = x509::Extension<'_>>, Error> {
    let mut r = Reader::new(raw);
    while !r.is_empty() {
        x509::read_extension(&mut r)?;
    }
    let mut r = Reader::new(raw);
    Ok(core::iter::from_fn(move || if r.is_empty() { None } else { x509::read_extension(&mut r).ok() }))
}

/// IssuingDistributionPoint: the full name must list `url`. onlyContainsUserCerts [1] is
/// fine for a leaf; [2] CA only, [3] some reasons, [4] indirect and [5] attribute
/// certificates fail.
fn check_idp(value: &[u8], url: &str) -> Result<(), Error> {
    let mut v = Reader::new(value);
    let seq = v.read_tag(der::SEQUENCE)?;
    v.finish()?;
    let mut r = Reader::new(seq.content);
    let mut named = false;
    while !r.is_empty() {
        let f = r.read()?;
        match f.tag {
            0xa0 => named = uris(f)?.any(|u| u == url.as_bytes()),
            0x81 => {}
            _ => return Err(Error::Shard),
        }
    }
    if named { Ok(()) } else { Err(Error::Shard) }
}

/// The URIs of a DistributionPointName `[0]` that holds a fullName `[0]`.
fn uris<'a>(dpn: Tlv<'a>) -> Result<impl Iterator<Item = &'a [u8]>, Error> {
    let mut d = Reader::new(dpn.content);
    let full = d.read_tag(0xa0)?;
    d.finish()?;
    let mut g = Reader::new(full.content);
    Ok(core::iter::from_fn(move || loop {
        let n = g.read().ok()?;
        if n.tag == 0x86 {
            return Some(n.content);
        }
    }))
}

/// The first `http://` cRLDistributionPoints URL that covers all reasons with no cRLIssuer.
pub fn distribution_point<'a>(c: &Certificate<'a>) -> Option<&'a str> {
    let ext = c.extensions.iter().find(|x| x.oid == OID_CRL_DP)?;
    let mut v = Reader::new(ext.value);
    let mut dps = Reader::new(v.read_tag(der::SEQUENCE).ok()?.content);
    while !dps.is_empty() {
        let mut dp = Reader::new(dps.read_tag(der::SEQUENCE).ok()?.content);
        let Ok(Some(name)) = dp.read_opt(0xa0) else { continue };
        if !dp.is_empty() {
            continue; // reasons [1] or cRLIssuer [2]
        }
        let url = uris(name).ok()?.find(|u| u.starts_with(b"http://"));
        if let Some(u) = url.and_then(|u| core::str::from_utf8(u).ok()) {
            return Some(u);
        }
    }
    None
}

/// A revocation check for a verified leaf and the certificate that signed it, at Unix time
/// `now`. `Err` is the reason to refuse the connection. `early`: the caller takes a check that still runs
/// as `Some`, and waits for it before it uses a byte of the peer. Without `early` the answer is never `Some`.
pub type Check = fn(leaf: &Certificate<'_>, issuer: &Certificate<'_>, now: i64, early: bool) -> Result<Option<Pending>, String>;

/// The rest of a check that still runs: wait for its answer.
pub type Pending = Box<dyn FnOnce() -> Result<(), String> + Send>;

static CHECK: std::sync::OnceLock<Check> = std::sync::OnceLock::new();

/// Set the revocation check that every verified chain runs (the network layer sets one that
/// fetches CRLs). The first call wins. With no check set, no chain is checked.
pub fn set_check(f: Check) {
    let _ = CHECK.set(f);
}

/// Run the check of [`set_check`]. A leaf that an anchor signed is not checked.
pub(crate) fn run_check(peer: &verify::VerifiedPeer<'_>, now: i64, early: bool) -> Result<Option<Pending>, String> {
    let (Some(check), Some(der)) = (CHECK.get(), peer.leaf_issuer()) else { return Ok(None) };
    let issuer = x509::parse(der).map_err(|_| "the issuer did not parse".to_string())?;
    check(peer.leaf(), &issuer, now, early)
}
