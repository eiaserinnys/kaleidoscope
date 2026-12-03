use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use rustls::{server::Acceptor, NamedGroup};

fn listen_for_first_group() -> (u16, Receiver<NamedGroup>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, receiver) = mpsc::channel();

    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut acceptor = Acceptor::default();
        loop {
            assert_ne!(acceptor.read_tls(&mut stream).unwrap(), 0);
            if let Some(hello) = acceptor.accept().unwrap() {
                sender
                    .send(hello.client_hello().named_groups().unwrap()[0])
                    .unwrap();
                break;
            }
        }
    });

    (port, receiver)
}

#[test]
fn blocking_http_offers_hybrid_group_first() {
    kaleidoscope_core::tls::install_crypto_provider();
    let (port, receiver) = listen_for_first_group();
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let _ = client.get(format!("https://127.0.0.1:{port}/")).send();
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
        NamedGroup::X25519MLKEM768
    );
}

#[test]
fn secure_websocket_offers_hybrid_group_first() {
    kaleidoscope_core::tls::install_crypto_provider();
    let (port, receiver) = listen_for_first_group();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let _ = tokio::time::timeout(
            Duration::from_secs(5),
            tokio_tungstenite::connect_async(format!("wss://127.0.0.1:{port}/")),
        )
        .await;
    });
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(5)).unwrap(),
        NamedGroup::X25519MLKEM768
    );
}
