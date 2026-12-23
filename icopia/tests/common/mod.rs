#![allow(dead_code)]
//! Minimal HTTP server for tests (Range, mid-stream cuts, forced status codes) and valid sample files.
use icopia::model::{IcloudAsset, IcloudPart, PartKind};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub enum Behavior {
    Serve(Vec<u8>),
    CutFirstTime { data: Vec<u8>, after: usize },
    Status(u16),
    /// Responds with `code` after waiting `ms` (e.g. a link expiring while requested).
    StatusAfter { code: u16, ms: u64 },
    /// The i-th request (0-based) to this path receives `data[i]` (or the last one if there are more).
    PerRequest(Vec<Vec<u8>>),
}

#[derive(Debug, Clone)]
pub struct Request {
    pub path: String,
    pub range: Option<String>,
}

pub struct Server {
    pub base: String,
    pub requests: Arc<Mutex<Vec<Request>>>,
}

impl Server {
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }
    pub fn requests_to(&self, path: &str) -> Vec<Request> {
        self.requests.lock().unwrap().iter().filter(|p| p.path == path).cloned().collect()
    }
    pub fn total_requests(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

pub fn server(routes: Vec<(&str, Behavior)>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let map: HashMap<String, Behavior> = routes.into_iter().map(|(r, c)| (r.to_string(), c)).collect();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    std::thread::spawn(move || {
        let mut cut: HashMap<String, bool> = HashMap::new();
        for s in listener.incoming().flatten() {
            handle(s, &map, &log, &mut cut);
        }
    });
    Server { base, requests }
}

fn handle(mut stream: TcpStream, map: &HashMap<String, Behavior>, requests: &Mutex<Vec<Request>>, cut: &mut HashMap<String, bool>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() {
        return;
    }
    // Query string (e.g. `?e=<expiry>`) is ignored when matching the route.
    let path = first.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap_or("/").to_string();
    let mut range = None;
    loop {
        let mut l = String::new();
        if reader.read_line(&mut l).unwrap_or(0) == 0 {
            break;
        }
        let l = l.trim_end();
        if l.is_empty() {
            break;
        }
        if let Some((k, v)) = l.split_once(':') {
            if k.eq_ignore_ascii_case("range") {
                range = Some(v.trim().to_string());
            }
        }
    }
    let prev = {
        let mut p = requests.lock().unwrap();
        let n = p.iter().filter(|x| x.path == path).count();
        p.push(Request { path: path.clone(), range: range.clone() });
        n
    };
    let from = range
        .as_deref()
        .and_then(|r| r.strip_prefix("bytes="))
        .and_then(|r| r.split('-').next())
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(0);
    match map.get(&path) {
        None => {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        Some(Behavior::Status(c)) => {
            let _ = write!(stream, "HTTP/1.1 {c} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        Some(Behavior::StatusAfter { code, ms }) => {
            std::thread::sleep(std::time::Duration::from_millis(*ms));
            let _ = write!(stream, "HTTP/1.1 {code} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        Some(Behavior::Serve(data)) => send(&mut stream, data, from, None),
        Some(Behavior::PerRequest(v)) => send(&mut stream, &v[prev.min(v.len() - 1)], from, None),
        Some(Behavior::CutFirstTime { data, after }) => {
            let first_time = cut.insert(path.clone(), true).is_none();
            send(&mut stream, data, from, if first_time { Some(*after) } else { None });
        }
    }
    let _ = stream.flush();
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn send(stream: &mut TcpStream, data: &[u8], from: usize, cut_after: Option<usize>) {
    let body = &data[from.min(data.len())..];
    let header = if from > 0 {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
            body.len(), from, data.len() - 1, data.len()
        )
    } else {
        format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())
    };
    let _ = stream.write_all(header.as_bytes());
    let n = cut_after.unwrap_or(body.len()).min(body.len());
    let _ = stream.write_all(&body[..n]);
}

pub fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

pub fn box_atom(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let mut v = ((8 + content.len()) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(content);
    v
}

pub fn heic(n: usize) -> Vec<u8> {
    let mut v = box_atom(b"ftyp", b"heic\0\0\0\0mif1heic");
    v.extend(box_atom(b"mdat", &pattern(n)));
    v
}

pub fn mov(n: usize) -> Vec<u8> {
    let mut v = box_atom(b"ftyp", b"qt  \0\0\0\0qt  ");
    v.extend(box_atom(b"mdat", &pattern(n)));
    v
}

pub fn jpeg(n: usize) -> Vec<u8> {
    // SOI + COM (length-prefixed segment) + empty SOS + "entropy" data without 0xFF + EOI.
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xFE, 0x00, 0x04, b'o', b'k', 0xFF, 0xDA, 0x00, 0x02];
    v.extend(pattern(n).into_iter().map(|b| if b == 0xFF { 0xFE } else { b }));
    v.extend([0xFF, 0xD9]);
    v
}

/// JPEG without end marker (like some originals stored that way in iCloud).
pub fn atypical_jpeg(n: usize) -> Vec<u8> {
    let mut v = jpeg(n);
    v.truncate(v.len() - 2);
    v
}

pub fn part(kind: PartKind, data: &[u8], url: String, ext: &str) -> IcloudPart {
    IcloudPart { kind, size: data.len() as u64, url, extension: ext.into(), checksum: "c".into() }
}

pub fn asset(id: &str, name: &str, date: &str, library: &str, parts: Vec<IcloudPart>) -> IcloudAsset {
    IcloudAsset { id: id.into(), library: library.into(), base_name: name.into(), date: date.into(), added_date: None, releasable: true, favorite: false, hidden: false, parts }
}
