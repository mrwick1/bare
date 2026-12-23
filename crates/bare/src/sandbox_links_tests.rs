//! The sandbox follows the system files that are links out of `/etc`. openSUSE links the trust store to `/var/lib/ca-certificates`.

use crate::sandbox::LINKS;

#[test]
fn trust_store_files_are_followed() {
    for f in bare_os::trust::UNIX_PEM_PATHS {
        assert!(LINKS.contains(&f), "{f} is not followed");
    }
}
