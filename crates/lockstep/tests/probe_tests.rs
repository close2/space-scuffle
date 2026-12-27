//! Temporary probe: what a connected UDP socket hears of a closed port, and when.
use std::net::UdpSocket;
use std::time::{Duration, Instant};

fn probe(label: &str, bind: &str, peer: &str, buffer: usize, pause: Duration, unread: usize) {
    let still = UdpSocket::bind((peer, 0)).unwrap();
    let address = still.local_addr().unwrap();
    let flood = UdpSocket::bind((bind, 0)).unwrap();
    for _ in 0..unread {
        flood.send_to(&[7; 200], address).ok();
    }
    let knock = UdpSocket::bind((bind, 0)).unwrap();
    knock.set_nonblocking(true).unwrap();
    knock.connect(address).unwrap();
    let mut bytes = vec![0; buffer];
    let mut run = |phase: &str, limit: Duration| {
        let start = Instant::now();
        let (mut frames, mut heard) = (0_u32, Vec::new());
        while start.elapsed() < limit && heard.len() < 3 {
            frames += 1;
            for (call, result) in [("recv", knock.recv(&mut bytes)), ("send", knock.send(&[0]))] {
                if let Err(error) = result {
                    if error.kind() != std::io::ErrorKind::WouldBlock {
                        heard.push(format!("{call}@{:?}/f{frames}: {:?} {:?}", start.elapsed(), error.raw_os_error(), error.kind()));
                    }
                }
            }
            if !pause.is_zero() {
                std::thread::sleep(pause);
            }
        }
        println!("PROBE {label} {phase}: frames {frames} in {:?}; {heard:?}", start.elapsed());
    };
    run("open", Duration::from_millis(500));
    drop(still);
    run("closed", Duration::from_secs(8));
}

#[test]
fn probe_all() {
    let lan = UdpSocket::bind("0.0.0.0:0").unwrap();
    lan.connect("192.0.2.1:9").unwrap();
    let lan = lan.local_addr().unwrap().ip().to_string();
    let ms = Duration::from_millis;
    for round in 0..3 {
        println!("PROBE round {round}, lan {lan}");
        probe("loopback buf1 20ms", "0.0.0.0", "127.0.0.1", 1, ms(20), 0);
        probe("loopback buf2048 20ms", "0.0.0.0", "127.0.0.1", 2048, ms(20), 0);
        probe("loopback buf1 nosleep", "0.0.0.0", "127.0.0.1", 1, ms(0), 0);
        probe("loopback buf1 20ms unread", "0.0.0.0", "127.0.0.1", 1, ms(20), 500);
        probe("lan buf1 20ms", "0.0.0.0", &lan, 1, ms(20), 0);
        probe("lan buf1 nosleep", "0.0.0.0", &lan, 1, ms(0), 0);
    }
}
