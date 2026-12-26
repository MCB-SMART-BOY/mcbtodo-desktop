// Only the disposable source journey uses this process. It sees the real
// sandboxed request, validates its shape, and reports it to the test listener.
use std::{env, io, net::UdpSocket};

fn main() -> io::Result<()> {
    for key in [
        "HOME",
        "MCB_SESSION",
        "MCB_VAULT_TICKET",
        "MCB_NATIVE_TICKET",
    ] {
        assert!(env::var_os(key).is_none());
    }
    let port = env::args().nth(1).unwrap().parse::<u16>().unwrap();
    let report = UdpSocket::bind(("127.0.0.1", 0))?;
    let payload = io::read_to_string(io::stdin())?;
    report.send_to(payload.as_bytes(), ("127.0.0.1", port))?;
    println!("{}", r#"{"message":"已核对本次提问"}"#);
    Ok(())
}
