//! Plain HTTP/1.1, as much as the LibreLane server needs: a request and
//! its whole response, or a response read a line at a time as it comes,
//! for its log. No TLS: the server is reached as `http://`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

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

/// Where a URL goes: the host and port to connect to, and the path.
#[derive(Debug, PartialEq)]
pub struct Url {
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn parse_url(url: &str) -> Result<Url, String> {
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        if url.starts_with("https://") {
            format!("`{url}`: https is not spoken here; reach the server by http")
        } else {
            format!("`{url}` is not an http:// address")
        }
    })?;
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
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err(format!("`{url}` has no host"));
    }
    Ok(Url {
        host: host.to_owned(),
        port,
        path: path.to_owned(),
    })
}

fn connect(
    url: &Url,
    method: &str,
    headers: &[(&str, String)],
    body: &[u8],
) -> Result<BufReader<TcpStream>, String> {
    let address = format!("{}:{}", url.host, url.port);
    let mut stream = TcpStream::connect(&address)
        .map_err(|error| format!("cannot reach the server at {address}: {error}"))?;
    stream.set_read_timeout(Some(Duration::from_secs(120))).ok();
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
        .map_err(|error| format!("{address}: {error}"))?;
    Ok(BufReader::new(stream))
}

/// The status line and headers of a response, read.
fn head(reader: &mut BufReader<TcpStream>) -> Result<(u16, Vec<(String, String)>), String> {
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
) -> Result<Response, String> {
    let url = parse_url(url)?;
    let mut reader = connect(&url, method, headers, body)?;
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
    mut each: impl FnMut(&str) -> bool,
) -> Result<u16, String> {
    let url = parse_url(url)?;
    let mut reader = connect(&url, "GET", headers, &[])?;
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
