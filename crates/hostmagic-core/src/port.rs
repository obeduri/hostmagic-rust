use rand::RngExt;
use std::collections::HashSet;
use std::net::TcpListener;

pub fn is_port_available(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let loopback_ok = TcpListener::bind(("127.0.0.1", port)).is_ok();
    let any_ok = TcpListener::bind(("0.0.0.0", port)).is_ok();
    loopback_ok && any_ok
}

fn is_reserved_standard_port(port: u16) -> bool {
    matches!(port, 80 | 443 | 3000 | 3001 | 5173)
}

/// Allocates `count` distinct free TCP ports, honoring preferred ports when valid and free,
/// otherwise choosing high ephemeral ports in `40000..=65535`.
pub fn allocate_unique_ports(count: usize, preferred: &[Option<u16>]) -> Vec<u16> {
    let mut allocated = HashSet::new();
    let mut results = Vec::with_capacity(count);
    let mut rng = rand::rng();

    for i in 0..count {
        let mut chosen = None;
        if let Some(Some(pref)) = preferred.get(i)
            && *pref >= 1024
            && !is_reserved_standard_port(*pref)
            && !allocated.contains(pref)
            && is_port_available(*pref)
        {
            chosen = Some(*pref);
        }

        if chosen.is_none() {
            let start = rng.random_range(40000u16..=60000u16);
            for offset in 0..=25535u16 {
                let candidate = 40000u16 + ((start - 40000 + offset) % 25535);
                if !is_reserved_standard_port(candidate)
                    && !allocated.contains(&candidate)
                    && is_port_available(candidate)
                {
                    chosen = Some(candidate);
                    break;
                }
            }
        }

        let final_port = chosen.unwrap_or_else(|| {
            TcpListener::bind(("127.0.0.1", 0))
                .and_then(|l| l.local_addr())
                .map(|a| a.port())
                .unwrap_or(45000 + i as u16)
        });

        allocated.insert(final_port);
        results.push(final_port);
    }

    results
}
