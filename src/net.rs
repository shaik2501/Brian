//! A quick look at whether anything listens on a local port. On Windows a connection to a closed local port takes
//! about two seconds to fail; binding the same port takes microseconds and fails only when something holds it.

use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};

/// True when nothing listens on 127.0.0.1:`port` (so a connection would only waste time failing).
/// False when the port is held (go ahead and connect) or when this cannot be told.
pub fn nothing_listening(port: u16) -> bool {
    TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn a_closed_port_is_answered_within_50_ms() {
        // find a free port, release it, and ask about it
        let p = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let t = Instant::now();
        assert!(nothing_listening(p));
        assert!(t.elapsed().as_millis() < 50, "took {:?}", t.elapsed());
    }

    #[test]
    fn a_port_with_a_listener_is_not_closed() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(!nothing_listening(l.local_addr().unwrap().port()));
    }

    #[test]
    fn the_working_window_check_is_quick_while_the_browser_is_not_running() {
        if !nothing_listening(crate::cdp::PORT) {
            return; // Brian's own browser is running on this computer: nothing to measure
        }
        let t = Instant::now();
        assert!(!crate::cdp::is_working_window("PRACTICE page"));
        assert!(t.elapsed().as_millis() < 50, "took {:?}", t.elapsed());
    }
}
