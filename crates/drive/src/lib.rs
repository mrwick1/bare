//! The test driver (S5 topics 2 and 3). It runs a journey of user steps (`steps.rs`) against a page through the control interface
//! (`bare::control`): the same hit testing, input events, timers and network as `bare --window`. It finds elements as a user names them
//! (`locate.rs`), waits for conditions with a time limit, and gives a JSON result with the console, the network requests and captures,
//! with the secrets hidden (`run.rs`). The binary is `bare-drive`.

mod bundle;
pub mod diag;
pub mod findmodel;
pub mod locate;
mod findrank;
mod ranktext;
pub mod run;
pub mod snap;
pub mod state;
pub mod steps;
pub mod suite;
pub use bare::browser_navigation::Permission;
pub use bare::{DownloadState, Downloads, Emulation, FakeMicrophone, Geo};
pub use bare::browser_doc_file::set_root as set_file_root;
pub use bare::profile;
#[cfg(test)]
mod state_permissions_tests;
#[cfg(test)]
mod locate_names_tests;
#[cfg(test)]
mod snap_find_query_tests;
#[cfg(test)]
mod run_body_text_tests;
#[cfg(test)]
mod steps_notification_tests;
#[cfg(test)]
mod diag_body_tests;
#[cfg(test)]
mod steps_route_tests;
#[cfg(test)]
mod diag_facts_tests;
#[cfg(test)]
mod diag_peek_tests;
#[cfg(test)]
mod findrank_parity_tests;
#[cfg(test)]
mod findrank_tokenizer_tests;
