//! Asks running game servers what they tell every player: version, players and map.
//! `query.protocol` of the template says how. Answers are untrusted (mods and plugins write them).

use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use halcyon_core::{GameInfo, PortProtocol, ServerPort};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use uuid::Uuid;

use crate::state::AppState;

const TIMEOUT: Duration = Duration::from_millis(1500);
/// Everybody who looks at a server shares one answer for that long.
const FRESH: Duration = Duration::from_secs(10);
/// Minecraft sends its icon along.
const MAX_ANSWER: usize = 512 * 1024;
const MAX_NAMES: usize = 100;

/// What the game says about itself, or `None` when it does not answer (still loading, or cannot be asked).
pub async fn game_info(
    state: &AppState,
    server_id: Uuid,
    ip: &str,
    ports: &[ServerPort],
) -> Option<GameInfo> {
    if let Some(known) = state.game_info.get(&server_id)
        && known.0.elapsed() < FRESH
    {
        return known.1.clone();
    }
    let protocol: Option<String> = sqlx::query_scalar(
        "SELECT t.parsed_spec->'spec'->'query'->>'protocol' FROM servers s JOIN templates t ON t.id = s.template_id WHERE s.id = $1",
    )
    .bind(server_id)
    .fetch_optional(&state.db)
    .await
    .ok()
    .flatten()
    .flatten();
    let info = match (ip.parse(), protocol) {
        (Ok(ip), Some(protocol)) => ask(&protocol, ip, ports).await,
        _ => None,
    };
    state
        .game_info
        .retain(|_, (at, _)| at.elapsed() < FRESH * 6);
    state
        .game_info
        .insert(server_id, (Instant::now(), info.clone()));
    info
}

async fn ask(protocol: &str, ip: IpAddr, ports: &[ServerPort]) -> Option<GameInfo> {
    let of = |wanted: PortProtocol| {
        ports
            .iter()
            .filter(move |p| p.protocol == wanted)
            .filter_map(move |p| Some((p, SocketAddr::new(ip, u16::try_from(p.port).ok()?))))
    };
    let game = of(PortProtocol::Tcp)
        .find(|(p, _)| p.name.starts_with("game"))
        .map(|(_, at)| at);
    let answer = async {
        match protocol {
            "minecraft" => minecraft(game?).await,
            "beammp" => beammp(game?).await,
            "steam" | "a2s" => {
                // Games differ in which of their ports answers; the wrong ones stay silent.
                let asked = of(PortProtocol::Udp).map(|(_, at)| Box::pin(a2s(at)));
                let mut open: Vec<_> = asked.collect();
                while !open.is_empty() {
                    let (info, _, rest) = futures::future::select_all(open).await;
                    if info.is_some() {
                        return info;
                    }
                    open = rest;
                }
                None
            }
            _ => None,
        }
    };
    tokio::time::timeout(TIMEOUT, answer).await.ok().flatten()
}

/// One line without control characters and Minecraft's colour codes, not longer than a page can show.
fn clean(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(if c.is_control() { ' ' } else { c });
        }
    }
    let line: String = out
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect();
    (!line.is_empty()).then_some(line)
}

fn text(value: &Value) -> Option<String> {
    value.as_str().and_then(clean)
}

fn number(value: &Value) -> Option<u32> {
    value
        .as_u64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .and_then(|n| u32::try_from(n).ok())
}

fn push_varint(out: &mut Vec<u8>, mut value: u32) {
    loop {
        let low = value.to_le_bytes()[0] & 0x7f;
        value >>= 7;
        out.push(if value == 0 { low } else { low | 0x80 });
        if value == 0 {
            return;
        }
    }
}

async fn read_varint(stream: &mut TcpStream) -> Option<usize> {
    let mut value = 0;
    for shift in [0, 7, 14, 21, 28] {
        let byte = stream.read_u8().await.ok()?;
        value |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

async fn read_exactly(stream: &mut TcpStream, length: usize) -> Option<Vec<u8>> {
    if length > MAX_ANSWER {
        return None;
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.ok()?;
    Some(body)
}

/// Server List Ping, what the server list of the game asks.
async fn minecraft(at: SocketAddr) -> Option<GameInfo> {
    let mut stream = TcpStream::connect(at).await.ok()?;
    let mut hello = vec![0];
    push_varint(&mut hello, 0);
    let host = at.ip().to_string();
    push_varint(&mut hello, u32::try_from(host.len()).ok()?);
    hello.extend(host.as_bytes());
    hello.extend(at.port().to_be_bytes());
    hello.push(1);
    let mut packet = Vec::new();
    push_varint(&mut packet, u32::try_from(hello.len()).ok()?);
    packet.extend(hello);
    packet.extend([1, 0]);
    stream.write_all(&packet).await.ok()?;
    read_varint(&mut stream).await?;
    if read_varint(&mut stream).await? != 0 {
        return None;
    }
    let length = read_varint(&mut stream).await?;
    parse_minecraft(&read_exactly(&mut stream, length).await?)
}

fn parse_minecraft(body: &[u8]) -> Option<GameInfo> {
    fn flat(part: &Value, out: &mut String) {
        match part {
            Value::String(s) => out.push_str(s),
            Value::Array(parts) => parts.iter().for_each(|p| flat(p, out)),
            Value::Object(o) => ["text", "extra"]
                .iter()
                .filter_map(|k| o.get(*k))
                .for_each(|p| flat(p, out)),
            _ => {}
        }
    }
    let status: Value = serde_json::from_slice(body).ok()?;
    let mut motd = String::new();
    flat(&status["description"], &mut motd);
    Some(GameInfo {
        version: text(&status["version"]["name"]),
        players: number(&status["players"]["online"]),
        max_players: number(&status["players"]["max"]),
        map: None,
        description: clean(&motd),
        online: status["players"]["sample"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| text(&p["name"]))
            .take(MAX_NAMES)
            .collect(),
        mods: None,
    })
}

/// `BeamMP` answers an `I` with its entry in the server list, all values as text.
async fn beammp(at: SocketAddr) -> Option<GameInfo> {
    let mut stream = TcpStream::connect(at).await.ok()?;
    stream.write_all(b"I").await.ok()?;
    let length = usize::try_from(stream.read_u32_le().await.ok()?).ok()?;
    parse_beammp(&read_exactly(&mut stream, length).await?)
}

fn parse_beammp(body: &[u8]) -> Option<GameInfo> {
    let info: Value = serde_json::from_slice(body).ok()?;
    let map = info["map"].as_str().unwrap_or_default();
    Some(GameInfo {
        version: text(&info["version"]),
        players: number(&info["players"]),
        max_players: number(&info["maxplayers"]),
        // "/levels/gridmap_v2/info.json"
        map: clean(
            map.trim_start_matches("/levels/")
                .split('/')
                .next()
                .unwrap_or_default(),
        ),
        description: text(&info["desc"]),
        online: info["playerslist"]
            .as_str()
            .unwrap_or_default()
            .split(';')
            .filter_map(clean)
            .take(MAX_NAMES)
            .collect(),
        mods: number(&info["modstotal"]),
    })
}

/// Valve's server query, which most games on Steam answer.
async fn a2s(at: SocketAddr) -> Option<GameInfo> {
    const ASK: &[u8] = b"\xff\xff\xff\xffTSource Engine Query\0";
    let local = if at.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let socket = UdpSocket::bind(local).await.ok()?;
    socket.connect(at).await.ok()?;
    socket.send(ASK).await.ok()?;
    let mut buffer = vec![0; 4096];
    for _ in 0..3 {
        let length = socket.recv(&mut buffer).await.ok()?;
        let answer = &buffer[..length];
        if let Some(challenge) = answer.strip_prefix(b"\xff\xff\xff\xffA") {
            socket.send(&[ASK, challenge].concat()).await.ok()?;
        } else {
            return parse_a2s(answer);
        }
    }
    None
}

fn parse_a2s(answer: &[u8]) -> Option<GameInfo> {
    fn word(rest: &mut &[u8]) -> Option<String> {
        let end = rest.iter().position(|b| *b == 0)?;
        let word = String::from_utf8_lossy(&rest[..end]).into_owned();
        *rest = &rest[end + 1..];
        Some(word)
    }
    fn skip(rest: &mut &[u8], count: usize) -> Option<()> {
        *rest = rest.get(count..)?;
        Some(())
    }
    let mut rest = answer.strip_prefix(b"\xff\xff\xff\xffI")?;
    skip(&mut rest, 1)?;
    let name = word(&mut rest)?;
    let map = word(&mut rest)?;
    word(&mut rest)?;
    word(&mut rest)?;
    skip(&mut rest, 2)?;
    let (players, max_players) = (*rest.first()?, *rest.get(1)?);
    skip(&mut rest, 7)?;
    let mut version = word(&mut rest)?;
    // Valheim keeps its real version in the keywords: "g=0.221.4,n=36,m="
    let keywords = (|| {
        let flags = *rest.first()?;
        skip(&mut rest, 1)?;
        skip(&mut rest, if flags & 0x80 == 0 { 0 } else { 2 })?;
        skip(&mut rest, if flags & 0x10 == 0 { 0 } else { 8 })?;
        if flags & 0x40 != 0 {
            skip(&mut rest, 2)?;
            word(&mut rest)?;
        }
        (flags & 0x20 != 0).then(|| word(&mut rest)).flatten()
    })();
    if let Some(real) = keywords
        .as_deref()
        .and_then(|k| k.split(',').find_map(|part| part.strip_prefix("g=")))
    {
        version = real.to_string();
    }
    Some(GameInfo {
        version: clean(&version),
        players: Some(players.into()),
        max_players: Some(max_players.into()),
        map: clean(&map),
        description: clean(&name),
        online: Vec::new(),
        mods: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use halcyon_core::PortExposure;
    use tokio::net::TcpListener;

    fn port(name: &str, number: u16, protocol: PortProtocol) -> ServerPort {
        ServerPort {
            id: Uuid::nil(),
            server_id: Uuid::nil(),
            name: name.to_string(),
            port: number.into(),
            protocol,
            exposure: PortExposure::Internal,
            external_ip: None,
            external_port: None,
            load_balancer_id: None,
            allocated_port: None,
        }
    }

    #[test]
    fn minecraft_with_colours_and_nested_text() {
        let info = parse_minecraft(
            r#"{"version":{"name":"Purpur 26.4.1"},"players":{"max":20,"online":1,"sample":[{"name":"Elia"}]},
                "description":{"text":"§aHello","extra":[" ",{"text":"wor\nld"}]}}"#
                .as_bytes(),
        )
        .expect("valid status");
        assert_eq!(info.version.as_deref(), Some("Purpur 26.4.1"));
        assert_eq!((info.players, info.max_players), (Some(1), Some(20)));
        assert_eq!(info.description.as_deref(), Some("Hello wor ld"));
        assert_eq!(info.online, ["Elia"]);
    }

    #[test]
    fn valheim_tells_its_version_in_the_keywords() {
        let mut answer = b"\xff\xff\xff\xffI\x11Our world\0World\0valheim\0\0\0\0\x03\x40\0dl\0\x001.0.0.0\0\xb1".to_vec();
        answer.extend([0; 10]);
        answer.extend(b"g=0.221.4,n=36,m=\0");
        let info = parse_a2s(&answer).expect("valid answer");
        assert_eq!(info.version.as_deref(), Some("0.221.4"));
        assert_eq!((info.players, info.max_players), (Some(3), Some(64)));
        assert_eq!(info.map.as_deref(), Some("World"));
        assert!(parse_a2s(&answer[..20]).is_none());
    }

    #[tokio::test]
    async fn beammp_is_asked_on_its_game_port() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("listen");
        let at = listener.local_addr().expect("address");
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            assert_eq!(stream.read_u8().await.expect("question"), b'I');
            let body = br#"{"version":"3.9.3","players":"2","maxplayers":"8","map":"/levels/beamtal/info.json","playerslist":"Elia;Wayan;","modstotal":"45","desc":""}"#;
            stream
                .write_u32_le(u32::try_from(body.len()).expect("short"))
                .await
                .expect("length");
            stream.write_all(body).await.expect("answer");
        });
        let ports = [
            port("game-udp", at.port(), PortProtocol::Udp),
            port("game-tcp", at.port(), PortProtocol::Tcp),
        ];
        let info = ask("beammp", at.ip(), &ports).await.expect("an answer");
        assert_eq!(info.version.as_deref(), Some("3.9.3"));
        assert_eq!(info.map.as_deref(), Some("beamtal"));
        assert_eq!(info.online, ["Elia", "Wayan"]);
        assert_eq!((info.players, info.mods), (Some(2), Some(45)));
    }

    #[tokio::test]
    async fn steam_takes_the_port_that_answers() {
        let silent = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
        let game = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
        let (a, b) = (
            silent.local_addr().expect("a"),
            game.local_addr().expect("b"),
        );
        tokio::spawn(async move {
            let mut buffer = [0; 64];
            let (_, from) = game.recv_from(&mut buffer).await.expect("question");
            game.send_to(b"\xff\xff\xff\xffA1234", from)
                .await
                .expect("challenge");
            let (length, from) = game.recv_from(&mut buffer).await.expect("again");
            assert!(buffer[..length].ends_with(b"1234"));
            game.send_to(
                b"\xff\xff\xff\xffI\x11N\0M\0f\0g\0\0\0\x01\x08\0dl\0\x002.6\0",
                from,
            )
            .await
            .expect("answer");
        });
        let ports = [
            port("game", a.port(), PortProtocol::Udp),
            port("query", b.port(), PortProtocol::Udp),
        ];
        let info = ask("steam", a.ip(), &ports).await.expect("an answer");
        assert_eq!(info.version.as_deref(), Some("2.6"));
        assert!(ask("none", a.ip(), &ports).await.is_none());
    }
}
