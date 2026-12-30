//! `path_latency` blocks in the engine, so it must hold nothing of the client's while it does.

use std::net::UdpSocket;
use std::thread::JoinHandle;

use super::*;

/// A connected client whose engine has one DNS server that never answers, so a probe runs for its whole timeout.
fn probing_client(name: &str) -> (Arc<Client>, PathBuf, UdpSocket) {
    let server = UdpSocket::bind("127.0.0.1:0").unwrap();
    server
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let envelope = serde_json::json!({
        "schema_version": 1,
        "profile_id": "probe",
        "routing": { "outbounds": { "a": { "type": "direct" } }, "rules": ["FINAL,DIRECT"] },
        "dns": { "servers": [{
            "name": "quiet",
            "url": format!("udp://{}", server.local_addr().unwrap()),
            "via": "direct",
        }] },
    });
    let (client, dir) = direct_client(name);
    client
        .backend()
        .start_envelope(&envelope.to_string())
        .unwrap();
    (client, dir, server)
}

/// Starts a probe and returns once its query has reached the server, that is while it is in flight.
fn probe_in_flight(client: &Arc<Client>, server: &UdpSocket) -> JoinHandle<Value> {
    let client = Arc::clone(client);
    let probe = std::thread::spawn(move || client.invoke("path_latency", Value::Null).unwrap());
    server.recv_from(&mut [0; 512]).expect("the probe's query");
    probe
}

#[test]
fn a_probe_in_flight_does_not_hold_the_backend_lock() {
    let (client, dir, server) = probing_client("probe-lock");
    let probe = probe_in_flight(&client, &server);
    // The network watch takes the backend for a moment at every sample, so one try can lose to it; the probe
    // itself runs for about a second, so the wait stays well under that.
    let waited = Instant::now();
    while client.backend.try_lock().is_err() {
        assert!(
            waited.elapsed() < Duration::from_millis(300),
            "backend held"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!probe.is_finished(), "the probe had ended");
    assert!(client.tun_switch.try_lock().is_ok());
    let answer = probe.join().unwrap();
    assert_eq!(answer["running"], true, "{answer}");
    let _ = client.backend().disconnect();
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_stop_while_a_probe_runs_ends() {
    let (client, dir, server) = probing_client("probe-stop");
    let probe = probe_in_flight(&client, &server);
    let (sender, receiver) = std::sync::mpsc::channel();
    let shared = Arc::clone(&client);
    std::thread::spawn(move || {
        let _ = shared.backend().disconnect();
        let _ = sender.send(());
    });
    receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("the stop ends");
    assert!(!client.backend().engine_running());
    assert_eq!(probe.join().unwrap()["running"], true);
    let after = client.invoke("path_latency", Value::Null).unwrap();
    assert_eq!(after["running"], false, "{after}");
    let _ = fs::remove_dir_all(dir);
}
