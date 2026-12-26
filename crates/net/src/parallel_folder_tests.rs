//! A pool thread has no agent's working folder (`parallel::Client::spawn`): in a host, it leaves the folder of the thread that started it.

#[cfg(target_os = "linux")]
#[test]
fn a_pool_thread_started_in_an_agent_folder_is_in_the_root_folder() {
    let dir = std::env::temp_dir().join(format!("bare-net-pool-folder-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir2 = dir.clone();
    let seen = std::thread::spawn(move || {
        bare_os::ipc::own_folder(&dir2).unwrap();
        let client = crate::http::Client::new();
        (std::env::current_dir().unwrap(), client.spawn(|_| std::env::current_dir().unwrap()).wait().unwrap())
    })
    .join()
    .unwrap();
    assert_eq!(seen.0, std::fs::canonicalize(&dir).unwrap());
    assert_eq!(seen.1, std::path::PathBuf::from("/"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A process that is no host keeps what it has: a pool thread shares the folder of the process.
#[test]
fn a_pool_thread_of_a_plain_process_has_the_folder_of_the_process() {
    let client = crate::http::Client::new();
    assert_eq!(client.spawn(|_| std::env::current_dir().unwrap()).wait().unwrap(), std::env::current_dir().unwrap());
}
