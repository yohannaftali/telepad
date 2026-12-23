//! Portainer servers (#171): registered in `telepad.db`, reached only
//! through an `ssh -N -L` tunnel to the Telepad host that runs them, with
//! an API access token kept in the OS password store. A read sends only
//! `GET` requests. Changes (#173: stack start / stop / delete / update,
//! container actions) go through the Portainer API with the user's own
//! token, only from an action the user confirmed ([`Action`],
//! [`update_stack`]).
//!
//! Portainer's HTTPS certificate is usually self-signed: it is trusted on
//! first use and its SHA-256 fingerprint is pinned in `telepad.db`; a
//! different certificate later is refused until the user accepts it (like
//! SSH `StrictHostKeyChecking=accept-new`).

pub use telepad_domain::portainer::*;

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::collector::SshSettings;
use crate::config::HostEntry;
use crate::db::tunnel::Tunnel;
use crate::secret::Secret;

/// OS password store service of the API tokens.
const SERVICE: &str = "Telepad Portainer";

/// How long one read may take.
const TIMEOUT: Duration = Duration::from_secs(20);

/// How long an action may take: starting or updating a stack runs
/// `docker compose up` (and pulls) before Portainer answers.
const ACTION_TIMEOUT: Duration = Duration::from_secs(600);

/// Most bytes one API answer may have.
const MAX_BODY: usize = 64 * 1024 * 1024;

/// The saved token of `name`, `None` when there is none.
pub fn load_token(name: &str) -> Result<Option<Secret>, String> {
    crate::db::secret::load_in(SERVICE, &token_key(name))
}

pub fn save_token(name: &str, token: &Secret) -> Result<(), String> {
    crate::db::secret::save_in(SERVICE, &token_key(name), token)
}

/// Remove the saved token; no error when there was none.
pub fn forget_token(name: &str) -> Result<(), String> {
    crate::db::secret::forget_in(SERVICE, &token_key(name))
}

/// A read: the data, and the certificate seen (to pin on first use).
pub type ReadResult = Result<(Snapshot, Option<String>), ReadError>;

/// Read a Portainer through its host (only `GET`s). `accept` is a new
/// certificate fingerprint the user accepted, used instead of the pinned one.
pub fn read(
    settings: &SshSettings,
    host: &HostEntry,
    p: &Portainer,
    token: &Secret,
    accept: Option<&str>,
) -> ReadResult {
    let conn = Conn::open(settings, host, p, token, accept)?;
    let result = read_with(&conn.client, token);
    let seen = conn.seen();
    result.map(|snap| (snap, seen))
}

/// A tunnel to one Portainer with its token; closed when dropped.
pub struct Conn {
    _tunnel: Tunnel,
    client: Client,
    token: Secret,
}

impl Conn {
    /// Open the tunnel (the pinned certificate, or `accept` instead).
    pub fn open(
        settings: &SshSettings,
        host: &HostEntry,
        p: &Portainer,
        token: &Secret,
        accept: Option<&str>,
    ) -> Result<Conn, ReadError> {
        if token.is_empty() {
            return Err(ReadError::NoToken);
        }
        let tunnel =
            Tunnel::open(settings, host, "127.0.0.1", p.port).map_err(ReadError::Unreachable)?;
        let pin = accept
            .map(str::to_string)
            .or_else(|| (!p.fingerprint.is_empty()).then(|| p.fingerprint.clone()));
        let client = Client {
            port: tunnel.local_port,
            https: p.https,
            pin,
            seen: Arc::new(Mutex::new(None)),
        };
        Ok(Conn {
            _tunnel: tunnel,
            client,
            token: token.clone(),
        })
    }

    /// The certificate seen on this connection.
    pub fn seen(&self) -> Option<String> {
        self.client.seen.lock().ok().and_then(|s| s.clone())
    }

    fn get(&self, path: &str) -> Result<Vec<u8>, ReadError> {
        self.client.get(path, Some(&self.token))
    }

    /// A stack with its compose file (#173, the stack editor).
    pub fn stack(&self, id: i64) -> Result<StackDetail, ReadError> {
        let mut d = parse_stack_detail(&self.get(&format!("/api/stacks/{id}"))?)?;
        // A git stack's file comes from the repository: shown read-only.
        d.file = parse_stack_file(&self.get(&format!("/api/stacks/{id}/file"))?)?;
        Ok(d)
    }

    /// The containers of a stack on its environment, through Portainer's
    /// Docker proxy.
    pub fn stack_containers(&self, s: &Stack) -> Result<Vec<StackContainer>, ReadError> {
        parse_containers(&self.get(&containers_path(s))?)
    }

    /// Run a confirmed action (#173).
    pub fn act(&self, a: &Action) -> Result<(), ReadError> {
        let (method, path) = a.request();
        self.client
            .request(method, &path, Some(&self.token), None, ACTION_TIMEOUT)
            .map(|_| ())
    }

    /// Update the stack's file and variables (#173). When `expect` is set
    /// and Portainer's UpdateDate differs (changed meanwhile), nothing is
    /// sent: [`ReadError::Changed`].
    pub fn update_stack(
        &self,
        u: &StackUpdate,
        expect: Option<Option<i64>>,
    ) -> Result<(), ReadError> {
        if let Some(expect) = expect {
            let now = parse_stack_detail(&self.get(&format!("/api/stacks/{}", u.id))?)?;
            if now.updated != expect {
                return Err(ReadError::Changed);
            }
        }
        let body = update_body(u);
        self.client
            .request(
                "PUT",
                &format!("/api/stacks/{}?endpointId={}", u.id, u.env),
                Some(&self.token),
                Some(body.as_bytes()),
                ACTION_TIMEOUT,
            )
            .map(|_| ())
    }
}

fn read_with(c: &Client, token: &Secret) -> Result<Snapshot, ReadError> {
    let status = c.get("/api/status", None)?;
    let version = parse_status(&status)?;
    if !version_ok(&version) {
        return Err(ReadError::TooOld(version));
    }
    let environments = parse_endpoints(&c.get("/api/endpoints", Some(token))?)?;
    let stacks = parse_stacks(&c.get("/api/stacks", Some(token))?)?;
    Ok(Snapshot {
        version,
        environments,
        stacks,
    })
}

struct Client {
    port: u16,
    https: bool,
    pin: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

impl Client {
    /// One `GET`; the body of a 2xx answer.
    fn get(&self, path: &str, token: Option<&Secret>) -> Result<Vec<u8>, ReadError> {
        self.request("GET", path, token, None, TIMEOUT)
    }

    /// One request; the body of a 2xx answer.
    fn request(
        &self,
        method: &str,
        path: &str,
        token: Option<&Secret>,
        body: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<Vec<u8>, ReadError> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let tcp = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| {
            ReadError::Unreachable(format!("cannot connect through the tunnel: {e}"))
        })?;
        let _ = tcp.set_read_timeout(Some(timeout));
        let _ = tcp.set_write_timeout(Some(TIMEOUT));
        let req = request_bytes(method, path, self.port, token, body);
        let raw = if self.https {
            self.tls(tcp, &req)?
        } else {
            exchange(tcp, &req).map_err(|e| ReadError::Unreachable(format!("no answer: {e}")))?
        };
        let (code, body) = parse_response(&raw).map_err(ReadError::Other)?;
        let msg = || api_message(&body).map_or(String::new(), |m| format!(": {m}"));
        match code {
            200..=299 => Ok(body),
            401 => Err(ReadError::Rejected),
            // A read refused means the token cannot see it at all; an
            // action refused is a permission of this user in Portainer.
            403 if method == "GET" => Err(ReadError::Rejected),
            403 => Err(ReadError::Other(format!(
                "Portainer refused this for your user (403){}",
                msg()
            ))),
            _ => Err(ReadError::Other(format!(
                "Portainer answered {code} for {method} {}{}",
                path.split('?').next().unwrap_or(path),
                msg()
            ))),
        }
    }

    fn tls(&self, tcp: TcpStream, req: &[u8]) -> Result<Vec<u8>, ReadError> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = Pin {
            want: self.pin.clone(),
            seen: self.seen.clone(),
            algs: provider.signature_verification_algorithms,
        };
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| ReadError::Other(e.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth();
        let name = rustls::pki_types::ServerName::IpAddress(IpAddr::V4(Ipv4Addr::LOCALHOST).into());
        let conn = rustls::ClientConnection::new(Arc::new(config), name)
            .map_err(|e| ReadError::Other(e.to_string()))?;
        let stream = rustls::StreamOwned::new(conn, tcp);
        exchange(stream, req).map_err(|e| {
            let seen = self.seen.lock().ok().and_then(|s| s.clone());
            match (&self.pin, seen) {
                (Some(pinned), Some(seen)) if !pinned.eq_ignore_ascii_case(&seen) => {
                    ReadError::CertChanged {
                        pinned: pinned.clone(),
                        seen,
                    }
                }
                _ => ReadError::Unreachable(format!(
                    "HTTPS failed ({e}); is the port an HTTP one? Edit and switch HTTPS off"
                )),
            }
        })
    }
}

/// The HTTP/1.1 request text. The token travels only in `X-API-Key`.
fn request_bytes(
    method: &str,
    path: &str,
    port: u16,
    token: Option<&Secret>,
    body: Option<&[u8]>,
) -> Vec<u8> {
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAccept: application/json\r\nUser-Agent: Telepad\r\nConnection: close\r\n"
    );
    if let Some(t) = token {
        req.push_str("X-API-Key: ");
        req.push_str(t.expose());
        req.push_str("\r\n");
    }
    let body = body.unwrap_or(&[]);
    if method != "GET" {
        if !body.is_empty() {
            req.push_str("Content-Type: application/json\r\n");
        }
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("\r\n");
    let mut out = req.into_bytes();
    out.extend_from_slice(body);
    out
}

/// Send `req`, read until the server closes (a TLS close without
/// close_notify still counts when something came).
fn exchange(mut s: impl Read + Write, req: &[u8]) -> std::io::Result<Vec<u8>> {
    s.write_all(req)?;
    s.flush()?;
    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > MAX_BODY {
                    return Err(std::io::Error::other("answer too large"));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && !out.is_empty() => break,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Status code and body of an HTTP/1.1 answer (Content-Length, chunked or
/// until close).
pub fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("no HTTP answer (is this Portainer's port?)")?;
    let head = String::from_utf8_lossy(&raw[..end]);
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap_or("");
    let code: u16 = status
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .filter(|_| status.starts_with("HTTP/"))
        .ok_or_else(|| {
            format!(
                "not an HTTP answer: {}",
                status.chars().take(60).collect::<String>()
            )
        })?;
    let mut chunked = false;
    let mut length: Option<usize> = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if k == "content-length" {
                length = v.parse().ok();
            }
        }
    }
    let rest = &raw[end + 4..];
    let body = if chunked {
        dechunk(rest)?
    } else if let Some(n) = length {
        rest.get(..n).ok_or("the answer was cut short")?.to_vec()
    } else {
        rest.to_vec()
    };
    Ok((code, body))
}

fn dechunk(mut b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let line_end = b
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or("bad chunked answer")?;
        let size_text = String::from_utf8_lossy(&b[..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| "bad chunk size")?;
        b = &b[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        out.extend_from_slice(b.get(..size).ok_or("the answer was cut short")?);
        b = b.get(size + 2..).unwrap_or(&[]);
    }
}

/// Portainer's error text (`{"message": …, "details": …}`).
fn api_message(body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let m = v.get("message").and_then(Value::as_str)?;
    let d = v.get("details").and_then(Value::as_str).unwrap_or("");
    Some(if d.is_empty() || d == m {
        m.to_string()
    } else {
        format!("{m} ({d})")
    })
}

fn json(body: &[u8]) -> Result<Value, ReadError> {
    serde_json::from_slice(body).map_err(|e| ReadError::Other(format!("not Portainer's JSON: {e}")))
}

/// `/api/status` (or `/api/system/status`): the version.
pub fn parse_status(body: &[u8]) -> Result<String, ReadError> {
    let v = json(body)?;
    v.get("Version")
        .or_else(|| v.get("version"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            ReadError::Other("this does not look like Portainer (no Version in /api/status)".into())
        })
}

fn int(v: &Value, k: &str) -> Option<i64> {
    v.get(k).and_then(Value::as_i64)
}

fn text(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn count(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(Value::as_u64)
}

/// `/api/endpoints`: the environments, counts from their latest snapshot.
pub fn parse_endpoints(body: &[u8]) -> Result<Vec<Environment>, ReadError> {
    let v = json(body)?;
    let list = v
        .as_array()
        .or_else(|| v.get("value").and_then(Value::as_array))
        .ok_or_else(|| ReadError::Other("no list of environments in /api/endpoints".into()))?;
    Ok(list
        .iter()
        .map(|e| {
            let snap = e
                .get("Snapshots")
                .and_then(Value::as_array)
                .and_then(|s| s.last());
            let (running, total, stacks) = match snap {
                Some(s) => {
                    let run = count(s, "RunningContainerCount");
                    let stop = count(s, "StoppedContainerCount");
                    (
                        run,
                        run.zip(stop).map(|(a, b)| a + b),
                        count(s, "StackCount"),
                    )
                }
                None => (None, None, None),
            };
            Environment {
                id: int(e, "Id").unwrap_or_default(),
                name: text(e, "Name"),
                kind: int(e, "Type").unwrap_or_default(),
                url: text(e, "URL"),
                up: int(e, "Status").map(|s| s == 1),
                stacks,
                running,
                total,
            }
        })
        .collect())
}

/// `/api/stacks`: every stack (no environment variables).
pub fn parse_stacks(body: &[u8]) -> Result<Vec<Stack>, ReadError> {
    let v = json(body)?;
    let list = v
        .as_array()
        .ok_or_else(|| ReadError::Other("no list of stacks in /api/stacks".into()))?;
    let time = |s: &Value, k: &str| int(s, k).filter(|t| *t > 0);
    Ok(list
        .iter()
        .map(|s| Stack {
            id: int(s, "Id").unwrap_or_default(),
            name: text(s, "Name"),
            kind: int(s, "Type").unwrap_or_default(),
            env: int(s, "EndpointId").unwrap_or_default(),
            active: int(s, "Status").map(|x| x == 1),
            deploying: int(s, "Status") == Some(3),
            failed: int(s, "Status") == Some(4),
            created: time(s, "CreationDate"),
            updated: time(s, "UpdateDate"),
            created_by: text(s, "CreatedBy"),
            updated_by: text(s, "UpdatedBy"),
        })
        .collect())
}

/// `/api/stacks/{id}`.
pub fn parse_stack_detail(body: &[u8]) -> Result<StackDetail, ReadError> {
    let v = json(body)?;
    if !v.is_object() {
        return Err(ReadError::Other("no stack in the answer".into()));
    }
    let env = v
        .get("Env")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .map(|e| EnvVar {
                    name: text(e, "name"),
                    value: text(e, "value"),
                })
                .collect()
        })
        .unwrap_or_default();
    let git = v
        .get("GitConfig")
        .filter(|g| !g.is_null())
        .map(|g| text(g, "URL"));
    Ok(StackDetail {
        id: int(&v, "Id").unwrap_or_default(),
        name: text(&v, "Name"),
        kind: int(&v, "Type").unwrap_or_default(),
        env_id: int(&v, "EndpointId").unwrap_or_default(),
        active: int(&v, "Status").map(|x| x == 1),
        env,
        git,
        updated: int(&v, "UpdateDate").filter(|t| *t > 0),
        file: String::new(),
    })
}

/// `/api/stacks/{id}/file`.
pub fn parse_stack_file(body: &[u8]) -> Result<String, ReadError> {
    let v = json(body)?;
    v.get("StackFileContent")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ReadError::Other("no StackFileContent in the answer".into()))
}

/// Docker's container list (through Portainer's proxy).
pub fn parse_containers(body: &[u8]) -> Result<Vec<StackContainer>, ReadError> {
    let v = json(body)?;
    let list = v
        .as_array()
        .ok_or_else(|| ReadError::Other("no list of containers".into()))?;
    let mut out: Vec<StackContainer> = list
        .iter()
        .map(|c| {
            let name = c
                .get("Names")
                .and_then(Value::as_array)
                .and_then(|n| n.first())
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim_start_matches('/')
                .to_string();
            let mut ports: Vec<String> = c
                .get("Ports")
                .and_then(Value::as_array)
                .map(|ps| {
                    ps.iter()
                        .filter_map(|p| {
                            let private = p.get("PrivatePort").and_then(Value::as_u64)?;
                            let proto = p.get("Type").and_then(Value::as_str).unwrap_or("tcp");
                            Some(match p.get("PublicPort").and_then(Value::as_u64) {
                                Some(public) => format!("{public}->{private}/{proto}"),
                                None => format!("{private}/{proto}"),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            ports.sort();
            ports.dedup();
            StackContainer {
                id: text(c, "Id"),
                name,
                image: text(c, "Image"),
                state: text(c, "State"),
                status: text(c, "Status"),
                ports: ports.join(", "),
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Portainer's update payload (`PullImage` too, for versions before 2.36).
fn update_body(u: &StackUpdate) -> String {
    serde_json::json!({
        "StackFileContent": u.file,
        "Env": u.vars,
        "Prune": u.prune,
        "RepullImageAndRedeploy": u.repull,
        "PullImage": u.repull,
    })
    .to_string()
}

/// SHA-256 of a DER certificate as `AB:CD:…`.
pub fn fingerprint(der: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(der)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Trust on first use: any certificate when nothing is pinned, else only
/// the pinned one. The handshake signature is still checked against the
/// certificate's key.
#[derive(Debug)]
struct Pin {
    want: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
    algs: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl rustls::client::danger::ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let fp = fingerprint(end_entity.as_ref());
        if let Ok(mut s) = self.seen.lock() {
            *s = Some(fp.clone());
        }
        match &self.want {
            Some(w) if !w.eq_ignore_ascii_case(&fp) => Err(rustls::Error::General(
                "the certificate is not the pinned one".into(),
            )),
            _ => Ok(rustls::client::danger::ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.algs.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/portainer")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// An answer nested without end is an error (#312). A parser that follows it
    /// runs out of stack, which ends the whole program, not only this test.
    #[test]
    fn endless_nesting_is_refused() {
        let mut v = "1".to_string();
        for _ in 0..400 {
            let text = format!("{}{v}{}", "[".repeat(120), "]".repeat(120))
                .replace('\\', "\\u005c")
                .replace('"', "\\u0022");
            v = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
        }
        for body in [v, "[".repeat(1_000_000)] {
            assert!(parse_status(body.as_bytes()).is_err());
            assert!(parse_stacks(body.as_bytes()).is_err());
            let lines = ["info=active|true|c|n".to_string(), format!("node={body}")];
            assert!(crate::cluster::parse_swarm(&lines).is_some());
        }
    }

    #[test]
    fn parses_status_endpoints_and_stacks() {
        assert_eq!(parse_status(&fixture("status.json")).unwrap(), "2.21.4");
        let envs = parse_endpoints(&fixture("endpoints.json")).unwrap();
        assert_eq!(envs.len(), 4);
        let local = &envs[0];
        assert_eq!(
            (local.id, local.name.as_str(), local.kind_name(), local.up),
            (1, "local", "Docker", Some(true))
        );
        assert_eq!(
            (local.running, local.total, local.stacks),
            (Some(7), Some(9), Some(3))
        );
        assert!(local.local() && local.address().is_empty());
        let agent = &envs[1];
        assert_eq!(agent.kind_name(), "Docker (agent)");
        assert_eq!(agent.address(), "192.0.2.21");
        assert_eq!(agent.up, Some(false));
        assert_eq!(envs[2].kind_name(), "Kubernetes (agent)");
        assert!(envs[2].kubernetes());
        // Edge: no snapshot yet, no URL.
        assert_eq!((envs[3].running, envs[3].stacks), (None, None));
        let stacks = parse_stacks(&fixture("stacks.json")).unwrap();
        assert_eq!(stacks.len(), 3);
        let s = &stacks[0];
        assert_eq!(
            (s.name.as_str(), s.kind_name(), s.env, s.active),
            ("shop", "Compose", 1, Some(true))
        );
        assert_eq!((s.created, s.updated), (Some(1_763_000_000), None));
        assert_eq!(s.created_by, "admin");
        assert_eq!(stacks[1].active, Some(false));
        assert_eq!(
            (stacks[0].state(), stacks[1].state()),
            ("active", "inactive")
        );
        let deploying = parse_stacks(br#"[{"Id":1,"Status":3},{"Id":2,"Status":4}]"#).unwrap();
        assert_eq!(
            (deploying[0].state(), deploying[1].state()),
            ("deploying", "error")
        );
        assert_eq!(stacks[2].kind_name(), "Swarm");
        // Environment variables are not kept anywhere.
        assert!(!format!("{stacks:?}").contains("hunter2"));
    }

    #[test]
    fn actions_build_the_documented_requests() {
        // #173: Portainer's stack routes and Docker's container routes
        // through Portainer's proxy; nothing else is ever called.
        let r = |a: Action| a.request();
        assert_eq!(
            r(Action::StackStart { id: 11, env: 2 }),
            ("POST", "/api/stacks/11/start?endpointId=2".into())
        );
        assert_eq!(
            r(Action::StackStop { id: 11, env: 2 }),
            ("POST", "/api/stacks/11/stop?endpointId=2".into())
        );
        assert_eq!(
            r(Action::StackDelete { id: 11, env: 2 }),
            (
                "DELETE",
                "/api/stacks/11?endpointId=2&external=false".into()
            )
        );
        let c = |op| Action::Container {
            env: 5,
            id: "abc".into(),
            op,
        };
        assert_eq!(
            r(c(ContainerOp::Resume)),
            (
                "POST",
                "/api/endpoints/5/docker/containers/abc/unpause".into()
            )
        );
        assert_eq!(
            r(c(ContainerOp::Kill)),
            ("POST", "/api/endpoints/5/docker/containers/abc/kill".into())
        );
        assert_eq!(
            r(c(ContainerOp::Remove { volumes: false })),
            (
                "DELETE",
                "/api/endpoints/5/docker/containers/abc?force=true&v=0".into()
            )
        );
        assert_eq!(
            r(c(ContainerOp::Remove { volumes: true })).1,
            "/api/endpoints/5/docker/containers/abc?force=true&v=1"
        );
        // Actions that fit the state.
        use ContainerOp::*;
        assert_eq!(
            ContainerOp::for_state("running"),
            [Stop, Restart, Pause, Kill, Remove { volumes: false }]
        );
        assert_eq!(ContainerOp::for_state("paused")[0], Resume);
        assert_eq!(ContainerOp::for_state("exited")[0], Start);
        // The request text: token only in X-API-Key, JSON body with its length.
        let u = StackUpdate {
            id: 11,
            env: 2,
            file: "services:\n  web:\n    image: nginx\n".into(),
            vars: vec![EnvVar {
                name: "MODE".into(),
                value: "dev".into(),
            }],
            prune: false,
            repull: true,
        };
        let body = update_body(&u);
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            v["StackFileContent"],
            "services:\n  web:\n    image: nginx\n"
        );
        assert_eq!(v["Env"][0]["name"], "MODE");
        assert_eq!(v["Env"][0]["value"], "dev");
        assert_eq!(
            (v["Prune"].as_bool(), v["RepullImageAndRedeploy"].as_bool()),
            (Some(false), Some(true))
        );
        let raw = request_bytes(
            "PUT",
            "/api/stacks/11?endpointId=2",
            4000,
            Some(&Secret::new("ptr_x")),
            Some(body.as_bytes()),
        );
        let text = String::from_utf8(raw).unwrap();
        assert!(text.starts_with("PUT /api/stacks/11?endpointId=2 HTTP/1.1\r\n"));
        assert!(text.contains("X-API-Key: ptr_x\r\n"));
        assert!(text.contains(&format!("Content-Length: {}\r\n", body.len())));
        assert!(text.ends_with(&body));
        let raw = request_bytes("POST", "/api/stacks/1/stop?endpointId=2", 1, None, None);
        assert!(
            String::from_utf8(raw)
                .unwrap()
                .contains("Content-Length: 0\r\n")
        );
    }

    #[test]
    fn env_text_from_a_file_or_pasted() {
        let text = "\u{feff}# made-up values\n\nMODE=dev\nexport DB_HOST = db.example\nQUOTED=\"a b\\n#c\"\nSINGLE='x \\n y'\nCUT=plain # note\nEMPTY=\nMODE=prod\n";
        let v = parse_env_text(text).unwrap();
        let pairs: Vec<(&str, &str)> = v
            .iter()
            .map(|e| (e.name.as_str(), e.value.as_str()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("MODE", "prod"),
                ("DB_HOST", "db.example"),
                ("QUOTED", "a b\n#c"),
                ("SINGLE", "x \\n y"),
                ("CUT", "plain"),
                ("EMPTY", ""),
            ]
        );
        let e = parse_env_text("OK=1\nno equals here\nBAD NAME=2\n").unwrap_err();
        assert!(e.contains("line 2") && e.contains("line 3"), "{e}");
        let mut vars = vec![EnvVar {
            name: "MODE".into(),
            value: "dev".into(),
        }];
        let (added, changed) = merge_env(&mut vars, v);
        assert_eq!((added, changed), (5, 1));
        assert_eq!(vars[0].value, "prod");
        assert_eq!(
            merge_env(&mut vars, parse_env_text("MODE=prod").unwrap()),
            (0, 0)
        );
    }

    #[test]
    fn parses_a_stack_its_file_and_its_containers() {
        let d = parse_stack_detail(&fixture("stack.json")).unwrap();
        assert_eq!(
            (d.id, d.name.as_str(), d.kind, d.env_id),
            (11, "shop", 2, 1)
        );
        assert_eq!(d.active, Some(true));
        assert_eq!(d.env.len(), 2);
        assert_eq!(
            (d.env[0].name.as_str(), d.env[0].value.as_str()),
            ("MODE", "dev")
        );
        assert_eq!(d.git, None);
        assert_eq!(d.updated, Some(1_763_050_000));
        let git =
            parse_stack_detail(br#"{"Id":3,"GitConfig":{"URL":"https://git.example/app.git"}}"#)
                .unwrap();
        assert_eq!(git.git.as_deref(), Some("https://git.example/app.git"));
        assert_eq!(
            parse_stack_file(br#"{"StackFileContent":"services: {}\n"}"#).unwrap(),
            "services: {}\n"
        );
        let cs = parse_containers(&fixture("containers.json")).unwrap();
        assert_eq!(cs.len(), 2);
        assert_eq!(
            (
                cs[0].name.as_str(),
                cs[0].state.as_str(),
                cs[0].ports.as_str()
            ),
            ("shop-db-1", "exited", "")
        );
        assert_eq!(cs[1].ports, "8080->80/tcp");
        let stack = Stack {
            id: 11,
            name: "shop".into(),
            kind: 2,
            env: 1,
            ..Default::default()
        };
        assert_eq!(
            containers_path(&stack),
            "/api/endpoints/1/docker/containers/json?all=1&filters=%7B%22label%22%3A%5B%22com.docker.compose.project%3Dshop%22%5D%7D"
        );
        let swarm = Stack {
            kind: 1,
            ..stack.clone()
        };
        assert!(containers_path(&swarm).contains("com.docker.stack.namespace"));
        let k8s = Stack {
            kind: 3,
            ..stack.clone()
        };
        assert!(stack_locked(&k8s, None).is_some());
        assert!(stack_locked(&stack, None).is_none());
    }

    #[test]
    fn http_answers_with_length_chunks_or_until_close() {
        let r = b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX: y\r\n\r\nhello-extra";
        assert_eq!(parse_response(r).unwrap(), (200, b"hello".to_vec()));
        let r = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\nWiki\r\n6;x=1\r\npedia \r\n0\r\n\r\n";
        assert_eq!(parse_response(r).unwrap(), (200, b"Wikipedia ".to_vec()));
        let r = b"HTTP/1.0 401 Unauthorized\r\n\r\n{\"message\":\"Unauthorized\"}";
        let (code, body) = parse_response(r).unwrap();
        assert_eq!(code, 401);
        assert_eq!(api_message(&body).as_deref(), Some("Unauthorized"));
        assert!(parse_response(b"SSH-2.0-OpenSSH_9.6\r\n\r\n").is_err());
        assert!(parse_response(b"garbage").is_err());
        let cut = b"HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\nshort";
        assert!(parse_response(cut).is_err());
    }

    #[test]
    fn names_tokens_urls_and_hosts() {
        assert!(check_name("Main").is_ok());
        assert!(check_name("  ").is_err());
        assert!(check_name("a\nb").is_err());
        assert!(check_name(&"x".repeat(65)).is_err());
        assert_eq!(token_key("Main"), "portainer:main");
        let host = HostEntry {
            hostname: "192.0.2.20".into(),
            ..HostEntry::new("docker1".parse().unwrap())
        };
        let p = Portainer {
            name: "Main".into(),
            alias: "docker1".into(),
            port: 9443,
            https: true,
            fingerprint: String::new(),
        };
        let base = p.web_url(&host);
        assert_eq!(base, "https://192.0.2.20:9443/");
        let envs = parse_endpoints(&fixture("endpoints.json")).unwrap();
        assert_eq!(
            env_url(&base, &envs[0]),
            "https://192.0.2.20:9443/#!/1/docker/dashboard"
        );
        assert_eq!(
            env_url(&base, &envs[2]),
            "https://192.0.2.20:9443/#!/3/kubernetes/dashboard"
        );
        let stacks = parse_stacks(&fixture("stacks.json")).unwrap();
        assert_eq!(
            stack_url(&base, &stacks[0]),
            "https://192.0.2.20:9443/#!/1/docker/stacks/shop?id=11&type=2&regular=true"
        );
        let other = HostEntry {
            hostname: "192.0.2.21".into(),
            ..HostEntry::new("docker2".parse().unwrap())
        };
        let edge = HostEntry::new("edge-box".parse().unwrap());
        let hosts = vec![host.clone(), other, edge];
        let alias = |e: &Environment| env_host(e, "docker1", &hosts).map(|h| h.alias.clone());
        assert_eq!(alias(&envs[0]).as_deref(), Some("docker1"), "local socket");
        assert_eq!(alias(&envs[1]).as_deref(), Some("docker2"), "agent address");
        assert_eq!(alias(&envs[2]), None);
        assert_eq!(alias(&envs[3]).as_deref(), Some("edge-box"), "Edge by name");
        let fp = fingerprint(b"not really a certificate");
        assert_eq!(fp.len(), 32 * 3 - 1);
        assert!(short_fp(&fp).ends_with('…'));
    }
}
