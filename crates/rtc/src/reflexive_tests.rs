//! Tests of the server reflexive address: a STUN server gives the public address of the call socket.

use crate::reflexive;
use rtc::stun::message::{BINDING_SUCCESS, Message, Setter};
use rtc::stun::xoraddr::XorMappedAddress;
use std::net::{SocketAddr, UdpSocket};

#[test]
fn a_stun_server_gives_the_public_address() {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let public: SocketAddr = "203.0.113.7:40001".parse().unwrap();
    let t = std::thread::spawn(move || {
        let mut buf = [0u8; 1500];
        let (n, from) = server.recv_from(&mut buf).unwrap();
        let mut req = Message::new();
        req.unmarshal_binary(&buf[..n]).unwrap();
        let mut res = Message::new();
        res.set_type(BINDING_SUCCESS);
        res.transaction_id = req.transaction_id;
        XorMappedAddress { ip: public.ip(), port: public.port() }.add_to(&mut res).unwrap();
        res.write_header();
        server.send_to(&res.raw, from).unwrap();
    });
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_nonblocking(true).unwrap();
    // A TCP or TLS server cannot answer on the UDP socket: the first UDP server is asked.
    let servers = vec![(vec!["turns:127.0.0.1:443?transport=tcp".to_owned(), format!("turn:127.0.0.1:{port}?transport=udp")], String::new(), String::new())];
    assert_eq!(reflexive(&socket, &servers), Some(public));
    t.join().unwrap();
    // The socket is non-blocking again for the call thread.
    let mut b = [0u8; 4];
    assert_eq!(socket.recv(&mut b).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn no_server_gives_no_address() {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    assert_eq!(reflexive(&socket, &[]), None);
}
