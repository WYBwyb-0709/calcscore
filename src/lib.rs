//! CalcScore · 音频转计算器谱
//! 轻量 Rust HTTP 服务 + 纯 HTML/CSS 移动端界面（零 JavaScript）
//! 桌面运行：cargo run --release；Android 通过 JNI 启动同一套服务。

pub mod audio;
pub mod dsp;
pub mod notation;
pub mod ui;

use std::collections::{HashMap, VecDeque};
use std::io::{Cursor, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tiny_http::{Header, ListenAddr, Method, Request, Response, Server};

use notation::{Grid, Options, Score, TransposeMode};

const MAX_BODY: usize = 45 * 1024 * 1024;
const MAX_CACHE: usize = 12;

struct Cached {
    score: Score,
    filename: String,
}

struct Cache {
    map: HashMap<String, Cached>,
    order: VecDeque<String>,
    seq: AtomicU64,
}

impl Cache {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            seq: AtomicU64::new(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as u64,
            ),
        }
    }

    fn insert(&mut self, score: Score, filename: String) -> String {
        let id = self.seq.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
        let token = format!("{:016x}", id);
        self.map.insert(token.clone(), Cached { score, filename });
        self.order.push_back(token.clone());
        while self.order.len() > MAX_CACHE {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
        token
    }
}

/// 后台启动 HTTP 服务，返回实际监听端口（传 ":0" 可自动分配端口）
pub fn start_server(addr: &str) -> std::io::Result<u16> {
    let server = Server::http(addr).map_err(|e| {
        // 保留真实错误类型，便于 Android 侧区分「权限不足」与「端口占用」
        let kind = e
            .downcast_ref::<std::io::Error>()
            .map(|io| io.kind())
            .unwrap_or(std::io::ErrorKind::Other);
        std::io::Error::new(kind, format!("{addr}: {e}"))
    })?;
    let port = match server.server_addr() {
        ListenAddr::IP(a) => a.port(),
        _ => 0,
    };
    let cache = Arc::new(Mutex::new(Cache::new()));
    std::thread::spawn(move || {
        for mut request in server.incoming_requests() {
            let cache = Arc::clone(&cache);
            std::thread::spawn(move || {
                let resp = handle(&mut request, &cache);
                let _ = request.respond(resp);
            });
        }
    });
    Ok(port)
}

/// Android JNI 入口：启动本地计算服务并返回监听端口。
///
/// 返回值：>0 为端口；-1 未知错误；-2 权限不足（缺少 INTERNET 权限）；
/// -3 端口占用；-4 其他绑定失败。
#[no_mangle]
pub extern "system" fn Java_com_calcscore_app_MainActivity_nativeStartServer(
    _env: *mut std::ffi::c_void,
    _thiz: *mut std::ffi::c_void,
) -> i32 {
    // 优先自动分配端口；被占用时依次尝试固定端口
    let mut last_err = None;
    for addr in ["127.0.0.1:0", "127.0.0.1:18080", "127.0.0.1:8080"] {
        match start_server(addr) {
            Ok(port) if port > 0 => return port as i32,
            Ok(_) => continue,
            Err(e) => {
                let kind = e.kind();
                last_err = Some(e);
                if kind == std::io::ErrorKind::PermissionDenied {
                    eprintln!("CalcScore：绑定 {addr} 被系统拒绝，通常是缺少 INTERNET 权限");
                    return -2;
                }
                if kind == std::io::ErrorKind::AddrInUse {
                    continue;
                }
            }
        }
    }
    match last_err {
        Some(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            eprintln!("CalcScore：所有候选端口均被占用：{e}");
            -3
        }
        Some(e) => {
            eprintln!("CalcScore 服务启动失败：{e}");
            -4
        }
        None => -1,
    }
}

fn handle(req: &mut Request, cache: &Arc<Mutex<Cache>>) -> Response<Cursor<Vec<u8>>> {
    let path = req.url().split('?').next().unwrap_or("/").to_string();
    match req.method() {
        Method::Get => match path.as_str() {
            "/" => html(200, ui::render_home()),
            "/update/check" => html(200, ui::render_home()),
            "/health" => text(200, "ok"),
            _ if path.starts_with("/wav/") => serve_wav(&path, cache),
            _ if path.starts_with("/download/") => serve_download(&path, cache),
            _ => html(404, ui::render_error("页面不存在")),
        },
        Method::Post if path == "/analyze" => do_analyze(req, cache),
        _ => html(405, ui::render_error("不支持的请求方式")),
    }
}

fn do_analyze(req: &mut Request, cache: &Arc<Mutex<Cache>>) -> Response<Cursor<Vec<u8>>> {
    let boundary = match req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Content-Type"))
        .and_then(|h| parse_boundary(h.value.as_str()))
    {
        Some(b) => b,
        None => return html(400, ui::render_error("请使用表单上传音频文件")),
    };

    let mut body = Vec::new();
    if req.as_reader().take((MAX_BODY + 1) as u64).read_to_end(&mut body).is_err() {
        return html(400, ui::render_error("读取上传数据失败"));
    }
    if body.len() > MAX_BODY {
        return html(413, ui::render_error("上传文件超过 40MB 上限"));
    }

    let form = match parse_multipart(&body, &boundary) {
        Ok(f) => f,
        Err(e) => return html(400, ui::render_error(&e)),
    };
    let (filename, data) = match form.file {
        Some(f) => f,
        None => return html(400, ui::render_error("没有收到音频文件")),
    };

    let opts = Options {
        parts: form.parts.clamp(1, 4),
        transpose: if form.keep_key {
            TransposeMode::Keep
        } else {
            TransposeMode::Auto
        },
        grid: form.grid,
        sensitivity: form.sensitivity,
    };

    let t0 = Instant::now();
    let audio = match audio::decode_audio(&data, &filename) {
        Ok(a) => a,
        Err(e) => return html(400, ui::render_error(&e)),
    };
    let analysis = dsp::analyze(&audio);
    let score = notation::convert(&audio, &analysis, &opts);
    eprintln!(
        "转谱完成：{} | {:.1}s | {:.0} BPM | {} 声部 | 耗时 {:.2}s",
        filename,
        audio.duration(),
        score.bpm,
        opts.parts,
        t0.elapsed().as_secs_f32()
    );

    let mut c = cache.lock().unwrap();
    let token = c.insert(score.clone(), filename.clone());
    drop(c);
    html(200, ui::render_result(&token, &score, &filename))
}

fn serve_wav(path: &str, cache: &Arc<Mutex<Cache>>) -> Response<Cursor<Vec<u8>>> {
    let parts: Vec<&str> = path.trim_start_matches("/wav/").split('/').collect();
    if parts.len() != 2 {
        return text(404, "not found");
    }
    let c = cache.lock().unwrap();
    let Some(entry) = c.map.get(parts[0]) else {
        return text(404, "expired");
    };
    let data = match parts[1] {
        "all" => entry.score.all_wav.clone(),
        n => match n.parse::<usize>() {
            Ok(i) => entry
                .score
                .parts
                .iter()
                .find(|p| p.index == i)
                .map(|p| p.wav.clone())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        },
    };
    if data.is_empty() {
        return text(404, "not found");
    }
    let mut resp = Response::from_data(data).with_status_code(200);
    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], &b"audio/wav"[..]) {
        resp = resp.with_header(h);
    }
    if let Ok(h) = Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=3600"[..]) {
        resp = resp.with_header(h);
    }
    resp
}

fn serve_download(path: &str, cache: &Arc<Mutex<Cache>>) -> Response<Cursor<Vec<u8>>> {
    let seg: Vec<&str> = path.trim_start_matches("/download/").split('/').collect();
    let c = cache.lock().unwrap();
    let Some(entry) = c.map.get(seg.first().copied().unwrap_or("")) else {
        return text(404, "expired");
    };
    let (name, content) = match seg.get(1).copied() {
        Some("all") => {
            let mut s = format!("计算器谱合集 · {}\n\n", entry.filename);
            for p in &entry.score.parts {
                s.push_str(&p.text);
                s.push_str("\n----------------------------------------\n\n");
            }
            ("calcscore_all.txt", s)
        }
        Some("part") => {
            let idx = seg.get(2).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1);
            match entry.score.parts.iter().find(|p| p.index == idx) {
                Some(p) => (
                    "calcscore_part.txt",
                    format!("来源：{}\n{}", entry.filename, p.text),
                ),
                None => return text(404, "not found"),
            }
        }
        _ => return text(404, "not found"),
    };
    let mut resp = Response::from_data(content.into_bytes()).with_status_code(200);
    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], &b"text/plain; charset=utf-8"[..]) {
        resp = resp.with_header(h);
    }
    if let Ok(h) = Header::from_bytes(
        &b"Content-Disposition"[..],
        format!("attachment; filename=\"{name}\"").as_bytes(),
    ) {
        resp = resp.with_header(h);
    }
    resp
}

struct Form {
    file: Option<(String, Vec<u8>)>,
    parts: usize,
    keep_key: bool,
    grid: Grid,
    sensitivity: f32,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            file: None,
            parts: 1,
            keep_key: false,
            grid: Grid::Standard,
            sensitivity: 1.0,
        }
    }
}

fn parse_boundary(ct: &str) -> Option<String> {
    for seg in ct.split(';') {
        let seg = seg.trim();
        if let Some(v) = seg.strip_prefix("boundary=") {
            return Some(v.trim_matches('"').to_string());
        }
    }
    None
}

fn parse_multipart(body: &[u8], boundary: &str) -> Result<Form, String> {
    let delim = format!("--{boundary}");
    let sep = format!("\r\n--{boundary}");
    let mut form = Form::default();
    let Some(first) = find_bytes(body, delim.as_bytes()) else {
        return Err("multipart 格式不正确".into());
    };
    let mut pos = first + delim.len();
    loop {
        let before = &body[pos..];
        let rest = before.strip_prefix(b"\r\n").unwrap_or(before);
        let offset = before.len() - rest.len();
        let Some(header_end) = find_bytes(rest, b"\r\n\r\n") else {
            break;
        };
        let headers = String::from_utf8_lossy(&rest[..header_end]);
        let data_start = pos + offset + header_end + 4;
        let Some(next_rel) = find_bytes(&body[data_start..], sep.as_bytes()) else {
            break;
        };
        // 二进制内容中可能含 \r\n，必须以完整边界为准
        let content = &body[data_start..data_start + next_rel];
        pos = data_start + next_rel + sep.len();
        let name = header_param(&headers, "name").unwrap_or_default();
        let filename = header_param(&headers, "filename");
        match (name.as_str(), filename) {
            ("audio", Some(fname)) => {
                if !content.is_empty() {
                    form.file = Some((fname, content.to_vec()));
                }
            }
            ("parts", _) => {
                form.parts = String::from_utf8_lossy(content)
                    .trim()
                    .parse()
                    .unwrap_or(1);
            }
            ("transpose", _) => {
                form.keep_key = String::from_utf8_lossy(content).trim() == "keep";
            }
            ("grid", _) => {
                form.grid = match String::from_utf8_lossy(content).trim().as_ref() {
                    "loose" => Grid::Loose,
                    "fine" => Grid::Fine,
                    _ => Grid::Standard,
                };
            }
            ("sensitivity", _) => {
                form.sensitivity = String::from_utf8_lossy(content)
                    .trim()
                    .parse()
                    .unwrap_or(1.0);
            }
            _ => {}
        }
    }
    Ok(form)
}

fn header_param(headers: &str, key: &str) -> Option<String> {
    for line in headers.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        if !k.trim().eq_ignore_ascii_case("Content-Disposition") {
            continue;
        }
        for seg in v.split(';') {
            let seg = seg.trim();
            if let Some(rest) = seg.strip_prefix(&format!("{key}=")) {
                return Some(rest.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
}

fn html(code: u16, body: String) -> Response<Cursor<Vec<u8>>> {
    let mut resp = Response::from_data(body.into_bytes()).with_status_code(code);
    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]) {
        resp = resp.with_header(h);
    }
    resp
}

fn text(code: u16, body: &str) -> Response<Cursor<Vec<u8>>> {
    let mut resp = Response::from_data(body.as_bytes().to_vec()).with_status_code(code);
    if let Ok(h) = Header::from_bytes(&b"Content-Type"[..], &b"text/plain; charset=utf-8"[..]) {
        resp = resp.with_header(h);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_parse_binary_with_crlf() {
        let body = b"--bnd\r\nContent-Disposition: form-data; name=\"audio\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nAB\r\nCD\x00\r\n--bnd\r\nContent-Disposition: form-data; name=\"parts\"\r\n\r\n3\r\n--bnd--\r\n";
        let form = parse_multipart(body, "bnd").unwrap();
        assert_eq!(form.file.as_ref().unwrap().0, "a.wav");
        assert_eq!(form.file.as_ref().unwrap().1, b"AB\r\nCD\x00");
        assert_eq!(form.parts, 3);
    }
}
