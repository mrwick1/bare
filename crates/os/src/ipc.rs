//! A process that serves several clients: a working folder for each client thread.
//!
//! Linux only. Another system gives an error, and the server there never serves more than one client.

use std::{io, path::Path};

/// Make the calling thread's working folder its own, and enter `dir`. After this the folder of the thread is not the folder of the
/// process: no other thread sees `dir`. A thread that this thread starts later shares the folder of this thread; a thread that
/// exists already (a pool thread) keeps its own.
pub fn own_folder(dir: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn unshare(flags: i32) -> i32;
        }
        const CLONE_FS: i32 = 0x200;
        // SAFETY: `unshare` takes flags only. It changes the file-system attributes (root, folder, umask) of the calling thread.
        if unsafe { unshare(CLONE_FS) } != 0 {
            return Err(io::Error::last_os_error());
        }
        std::env::set_current_dir(dir)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = dir;
        Err(io::Error::new(io::ErrorKind::Unsupported, "a working folder for each client needs Linux"))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn a_thread_has_its_own_folder_and_the_process_keeps_its_own() {
        let root = std::env::temp_dir().join(format!("bare-os-folder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let before = std::env::current_dir().unwrap();
        let dir = root.clone();
        let inside = std::thread::spawn(move || {
            super::own_folder(&dir).unwrap();
            std::fs::write("here.txt", "x").unwrap();
            std::env::current_dir().unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(inside, std::fs::canonicalize(&root).unwrap());
        assert_eq!(std::env::current_dir().unwrap(), before);
        assert!(root.join("here.txt").exists() && !before.join("here.txt").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
