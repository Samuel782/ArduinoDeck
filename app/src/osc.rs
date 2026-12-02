//! Uscita OSC via UDP (TouchDesigner, QLab, Resolume, Reaper, Max/MSP...).

use rosc::{encoder, OscMessage, OscPacket, OscType};
use std::net::{ToSocketAddrs, UdpSocket};
use std::sync::OnceLock;

fn socket() -> Result<&'static UdpSocket, String> {
    static SOCK: OnceLock<Result<UdpSocket, String>> = OnceLock::new();
    SOCK.get_or_init(|| UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string()))
        .as_ref()
        .map_err(|e| format!("socket UDP non disponibile: {e}"))
}

/// "1" → int, "0.5" → float, true/false → bool, "testo tra virgolette" o altro → stringa.
/// Prefissi espliciti: i:  f:  s:
pub fn parse_args(s: &str) -> Vec<OscType> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                was_quoted = true;
            }
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() || was_quoted {
                    tokens.push((std::mem::take(&mut cur), was_quoted));
                }
                was_quoted = false;
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() || was_quoted {
        tokens.push((cur, was_quoted));
    }

    tokens
        .into_iter()
        .map(|(t, q)| {
            if q {
                return OscType::String(t);
            }
            if let Some(v) = t.strip_prefix("s:") {
                return OscType::String(v.into());
            }
            if let Some(v) = t.strip_prefix("i:") {
                return v.parse().map(OscType::Int).unwrap_or(OscType::String(t.clone()));
            }
            if let Some(v) = t.strip_prefix("f:") {
                return v.parse().map(OscType::Float).unwrap_or(OscType::String(t.clone()));
            }
            match t.as_str() {
                "true" => OscType::Bool(true),
                "false" => OscType::Bool(false),
                _ => {
                    if let Ok(i) = t.parse::<i32>() {
                        OscType::Int(i)
                    } else if let Ok(f) = t.parse::<f32>() {
                        OscType::Float(f)
                    } else {
                        OscType::String(t)
                    }
                }
            }
        })
        .collect()
}

pub fn send(target: &str, address: &str, args: &str) -> Result<(), String> {
    let address = address.trim();
    if !address.starts_with('/') {
        return Err(format!("l'indirizzo OSC deve iniziare con / (\"{address}\")"));
    }
    let addr = target
        .trim()
        .to_socket_addrs()
        .map_err(|e| format!("destinazione OSC \"{target}\" non valida: {e}"))?
        .next()
        .ok_or_else(|| format!("destinazione OSC \"{target}\" non risolta"))?;
    let packet = OscPacket::Message(OscMessage { addr: address.to_string(), args: parse_args(args) });
    let bytes = encoder::encode(&packet).map_err(|e| e.to_string())?;
    socket()?.send_to(&bytes, addr).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args() {
        assert_eq!(
            parse_args(r#"1 0.5 true "ciao mondo" s:42 testo"#),
            vec![
                OscType::Int(1),
                OscType::Float(0.5),
                OscType::Bool(true),
                OscType::String("ciao mondo".into()),
                OscType::String("42".into()),
                OscType::String("testo".into()),
            ]
        );
        assert!(parse_args("  ").is_empty());
    }

    #[test]
    fn roundtrip() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        let target = rx.local_addr().unwrap().to_string();
        send(&target, "/deck/key", "5 1.0").unwrap();
        let mut buf = [0u8; 256];
        let n = rx.recv(&mut buf).unwrap();
        let (_, pkt) = rosc::decoder::decode_udp(&buf[..n]).unwrap();
        match pkt {
            OscPacket::Message(m) => {
                assert_eq!(m.addr, "/deck/key");
                assert_eq!(m.args, vec![OscType::Int(5), OscType::Float(1.0)]);
            }
            _ => panic!("bundle inatteso"),
        }
    }
}
