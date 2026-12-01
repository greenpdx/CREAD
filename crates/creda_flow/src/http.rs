//! HTTP/1.1, plain or over TLS, as much as the LibreLane server needs: a
//! request and its whole response, or a response read a line at a time as
//! it comes, for its log. Over TLS (`https://`), the server's certificate is
//! trusted if a public authority signed it, or if it is the one in the file
//! given (the server's own, self-signed).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};

/// A response: its status and body.
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Response {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Where a URL goes: over TLS or not, the host and port to connect to,
/// and the path.
#[derive(Debug, PartialEq)]
pub struct Url {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn parse_url(url: &str) -> Result<Url, String> {
    let (secure, rest) = if let Some(rest) = url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err(format!("`{url}` is not an https:// or http:// address"));
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse()
                .map_err(|_| format!("`{url}`: the port `{port}` is not a number"))?,
        ),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(format!("`{url}` has no host"));
    }
    Ok(Url {
        secure,
        host: host.to_owned(),
        port,
        path: path.to_owned(),
    })
}

/// A connection, plain or over TLS.
enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = match self {
            Stream::Plain(stream) => stream.read(buffer),
            Stream::Tls(stream) => stream.read(buffer),
        };
        // A server that closes without TLS's goodbye has still said all.
        match read {
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => Ok(0),
            other => other,
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.write(buffer),
            Stream::Tls(stream) => stream.write(buffer),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(stream) => stream.flush(),
            Stream::Tls(stream) => stream.flush(),
        }
    }
}

/// TLS trusting the public authorities, and the certificates in `trust`.
fn tls(trust: Option<&Path>) -> Result<Arc<rustls::ClientConfig>, String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(trust) = trust {
        let certificates: Vec<CertificateDer> = CertificateDer::pem_file_iter(trust)
            .and_then(|each| each.collect::<Result<_, _>>())
            .map_err(|error| format!("{}: {error}", trust.display()))?;
        if certificates.is_empty() {
            return Err(format!("{}: no certificate in it", trust.display()));
        }
        for certificate in certificates {
            roots
                .add(certificate)
                .map_err(|error| format!("{}: {error}", trust.display()))?;
        }
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|error| error.to_string())?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(Arc::new(config))
}

fn connect(
    url: &Url,
    method: &str,
    headers: &[(&str, String)],
    body: &[u8],
    trust: Option<&Path>,
) -> Result<BufReader<Stream>, String> {
    let address = format!("{}:{}", url.host, url.port);
    let plain = TcpStream::connect(&address)
        .map_err(|error| format!("cannot reach the server at {address}: {error}"))?;
    plain.set_read_timeout(Some(Duration::from_secs(120))).ok();
    let mut stream = if url.secure {
        let name = ServerName::try_from(url.host.clone())
            .map_err(|_| format!("`{}` is not a name TLS can check", url.host))?;
        let connection =
            rustls::ClientConnection::new(tls(trust)?, name).map_err(|error| error.to_string())?;
        Stream::Tls(Box::new(rustls::StreamOwned::new(connection, plain)))
    } else {
        Stream::Plain(plain)
    };
    let mut request = format!(
        "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nUser-Agent: creda\r\n",
        url.path, url.host
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() || method == "POST" {
        request.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .and_then(|()| stream.write_all(body))
        .and_then(|()| stream.flush())
        .map_err(|error| match error.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
            Some(rustls::Error::InvalidCertificate(why)) => format!(
                "{address}: its certificate is not trusted ({why:?}): if it is the server's own, name it in CREDA_FLOW_CA"
            ),
            _ => format!("{address}: {error}"),
        })?;
    Ok(BufReader::new(stream))
}

/// The status line and headers of a response, read.
fn head(reader: &mut BufReader<Stream>) -> Result<(u16, Vec<(String, String)>), String> {
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|error| error.to_string())?;
    let status = line
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| format!("the server answered `{}`, not HTTP", line.trim()))?;
    let mut headers = Vec::new();
    loop {
        line.clear();
        reader
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    Ok((status, headers))
}

fn chunked(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked")
    })
}

/// The body of a chunked response, put back together.
pub fn unchunk(reader: &mut impl BufRead) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        reader
            .read_line(&mut size)
            .map_err(|error| error.to_string())?;
        let size = size.trim().split(';').next().unwrap_or("");
        let size = usize::from_str_radix(size, 16)
            .map_err(|_| format!("a chunk's size `{size}` is not hexadecimal"))?;
        if size == 0 {
            return Ok(body);
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader
            .read_exact(&mut body[start..])
            .map_err(|error| error.to_string())?;
        let mut end = [0; 2];
        reader
            .read_exact(&mut end)
            .map_err(|error| error.to_string())?;
    }
}

/// A request, and its whole response.
pub fn request(
    url: &str,
    method: &str,
    headers: &[(&str, String)],
    body: &[u8],
    trust: Option<&Path>,
) -> Result<Response, String> {
    let url = parse_url(url)?;
    let mut reader = connect(&url, method, headers, body, trust)?;
    let (status, response_headers) = head(&mut reader)?;
    let body = if chunked(&response_headers) {
        unchunk(&mut reader)?
    } else {
        let mut body = Vec::new();
        reader
            .read_to_end(&mut body)
            .map_err(|error| error.to_string())?;
        body
    };
    Ok(Response { status, body })
}

/// A request whose response is read a line at a time as it comes, each
/// given to `each` until it says to stop or the response ends.
pub fn lines(
    url: &str,
    headers: &[(&str, String)],
    trust: Option<&Path>,
    mut each: impl FnMut(&str) -> bool,
) -> Result<u16, String> {
    let url = parse_url(url)?;
    let mut reader = connect(&url, "GET", headers, &[], trust)?;
    let (status, response_headers) = head(&mut reader)?;
    if status != 200 {
        return Ok(status);
    }
    let mut pending = String::new();
    let mut give = |text: &str, pending: &mut String| -> bool {
        pending.push_str(text);
        while let Some(at) = pending.find('\n') {
            let line: String = pending.drain(..=at).collect();
            if !each(line.trim_end_matches(['\r', '\n'])) {
                return false;
            }
        }
        true
    };
    if chunked(&response_headers) {
        loop {
            let mut size = String::new();
            if reader
                .read_line(&mut size)
                .map_err(|error| error.to_string())?
                == 0
            {
                break;
            }
            let size =
                usize::from_str_radix(size.trim().split(';').next().unwrap_or(""), 16).unwrap_or(0);
            if size == 0 {
                break;
            }
            let mut chunk = vec![0; size];
            reader
                .read_exact(&mut chunk)
                .map_err(|error| error.to_string())?;
            let mut end = [0; 2];
            reader
                .read_exact(&mut end)
                .map_err(|error| error.to_string())?;
            if !give(&String::from_utf8_lossy(&chunk), &mut pending) {
                break;
            }
        }
    } else {
        let mut line = String::new();
        while reader
            .read_line(&mut line)
            .map_err(|error| error.to_string())?
            > 0
        {
            if !give(&line, &mut pending) {
                break;
            }
            line.clear();
        }
    }
    Ok(status)
}
