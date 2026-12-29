//! `Client::clear_memory_cache` empties the in-memory reply cache that the client and its forks share, and frees the replies.

use super::*;

#[test]
fn clear_memory_cache_frees_the_replies_of_all_forks() {
    let client = Client::new();
    let fork = client.fork();
    let reply = Arc::new(Response { status: 200, body: vec![0; 1 << 20], ..Response::default() });
    let weak = Arc::downgrade(&reply);
    client.cache.lock().unwrap().put((Scheme::Http, "h".to_string(), 80, "/a".to_string()), reply, Duration::from_secs(60), 0, String::new());
    fork.clear_memory_cache();
    let cache = client.cache.lock().unwrap();
    assert_eq!((cache.map.len(), cache.bytes), (0, 0));
    assert!(weak.upgrade().is_none());
}
