//! Networking: turn a URL into the bytes of a page.

pub mod adprune;
#[cfg(test)]
mod adprune_tests;
pub mod blocklist;
pub mod capture;
#[cfg(test)]
mod capture_tests;
pub mod cause;
pub mod cookie;
pub mod dns;
mod encoding;
// `pub mod` makes the module visible to other crates: `bare_net::dns`.
mod h2;
mod hpack;
pub mod hsts;
#[cfg(test)]
mod hsts_tests;
pub mod http;
pub mod parallel;
#[cfg(test)]
mod parallel_folder_tests;
#[cfg(test)]
mod parallel_gate_keys_tests;
#[cfg(test)]
mod parallel_gate_tests;
#[cfg(test)]
mod parallel_wake_tests;
pub mod replay;
mod revocation;
#[cfg(test)]
mod revocation_tests;
#[cfg(test)]
mod revocation_disk_tests;
pub mod routes;
#[cfg(test)]
mod routes_tests;
pub mod tcp;
pub mod trace;
pub mod vclock;
pub mod ws;
#[cfg(test)]
mod ws_tests;
#[cfg(test)]
mod ws_deflate_tests;
