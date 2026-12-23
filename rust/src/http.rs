//! Every request goes through [`Http`], so the tests can answer in place of the internet.

use crate::types::{Cancel, Error};
use std::io::Read;
use std::time::{Duration, Instant};

pub const USER_AGENT: &str = concat!("LyricsMarquee/", env!("CARGO_PKG_VERSION"), " (https://github.com/Peter11300/LyricsMarquee)");

#[derive(Clone, Debug)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Sent with POST when present.
    pub body: Option<String>,
    pub timeout: Duration,
    /// A longer answer is an error.
    pub max_bytes: u64,
}

impl Request {
    pub fn get(url: impl Into<String>) -> Self {
        Self { url: url.into(), headers: vec![("User-Agent".into(), USER_AGENT.into())], body: None, timeout: Duration::from_secs(10), max_bytes: 10 * 1024 * 1024 }
    }
    /// Replaces a header of the same name.
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
        self.headers.push((name.into(), value.into()));
        self
    }
    pub fn post(mut self, body: String) -> Self {
        self.body = Some(body);
        self
    }
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
    pub fn max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json(&self) -> Result<serde_json::Value, Error> {
        Ok(serde_json::from_slice(&self.body)?)
    }
}

/// Called with (bytes so far, bytes in total or 0).
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64);

pub trait Http: Send + Sync {
    /// Any status is an answer; an error means there was none.
    fn send(&self, request: &Request, cancel: &Cancel) -> Result<Response, Error>;
    /// Into a file, however large. The file is removed when the download breaks off.
    fn download(&self, url: &str, user_agent: &str, file: &std::path::Path, progress: Progress) -> Result<(), Error>;
}

/// A download may take long, but when nothing arrives for this time it has failed.
const STALLED: Duration = if cfg!(test) { Duration::from_millis(500) } else { Duration::from_secs(30) };
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

pub struct Internet(ureq::Agent);

impl Default for Internet {
    fn default() -> Self {
        let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        Self(ureq::Agent::config_builder().tls_config(tls).http_status_as_error(false).build().into())
    }
}

fn failed(err: impl std::fmt::Display) -> Error {
    Error::Failed(err.to_string())
}

/// Reads to the end, looking at `cancel` between the pieces.
fn copy(mut from: impl Read, cancel: &Cancel, mut piece: impl FnMut(&[u8]) -> Result<(), Error>) -> Result<(), Error> {
    let mut buffer = [0u8; 64 * 1024];
    loop {
        cancel.check()?;
        match from.read(&mut buffer).map_err(failed)? {
            0 => return Ok(()),
            n => piece(&buffer[..n])?,
        }
    }
}

impl Http for Internet {
    fn send(&self, request: &Request, cancel: &Cancel) -> Result<Response, Error> {
        cancel.check()?;
        let mut builder = ureq::http::Request::builder().uri(&request.url).method(if request.body.is_some() { "POST" } else { "GET" });
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let result = match &request.body {
            Some(body) => self.0.run(self.0.configure_request(builder.body(body.clone()).map_err(failed)?).timeout_global(Some(request.timeout)).build()),
            None => self.0.run(self.0.configure_request(builder.body(()).map_err(failed)?).timeout_global(Some(request.timeout)).build()),
        };
        cancel.check()?;
        let mut answer = result.map_err(failed)?;
        let headers = answer.headers().iter().map(|(n, v)| (n.to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned())).collect();
        let mut body = Vec::new();
        copy(answer.body_mut().as_reader(), cancel, |piece| {
            if (body.len() + piece.len()) as u64 > request.max_bytes {
                return Err(Error::Failed("Answer too large".into()));
            }
            body.extend_from_slice(piece);
            Ok(())
        })?;
        Ok(Response { status: answer.status().as_u16(), headers, body })
    }

    fn download(&self, url: &str, user_agent: &str, file: &std::path::Path, progress: Progress) -> Result<(), Error> {
        let mut answer = self.0.get(url).header("User-Agent", user_agent).config().timeout_connect(Some(STALLED)).timeout_per_read(Some(STALLED)).build().call().map_err(failed)?;
        if !answer.status().is_success() {
            return Err(Error::Failed(format!("HTTP {}", answer.status().as_u16())));
        }
        let total = answer.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
        let result = (|| {
            use std::io::Write;
            let mut out = std::fs::File::create(file)?;
            let mut received = 0u64;
            let mut told = None::<Instant>;
            copy(answer.body_mut().as_reader(), &Cancel::new(), |piece| {
                out.write_all(piece)?;
                received += piece.len() as u64;
                if told.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) {
                    told = Some(Instant::now());
                    progress(received, total);
                }
                Ok(())
            })?;
            if total > 0 && received != total {
                return Err(Error::Failed("The connection broke off".into()));
            }
            Ok(out.sync_all()?)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(file);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_file::tests::TempDir;
    use std::io::Write;
    use std::net::TcpListener;

    /// Sends `sent` of 1 MB, then nothing more while the connection stays open.
    fn server(sent: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", 1 << 20).as_bytes());
            let _ = stream.write_all(&vec![7; sent]);
            std::thread::sleep(Duration::from_secs(5));
        });
        url
    }

    #[test]
    fn a_download_arrives_whole_and_is_not_reported_for_every_piece() {
        let dir = TempDir::new();
        let mut reports = 0;
        Internet::default().download(&server(1 << 20), "test", &dir.0.join("f"), &mut |_, total| { assert_eq!(total, 1 << 20); reports += 1 }).unwrap();
        assert_eq!(std::fs::read(dir.0.join("f")).unwrap(), vec![7; 1 << 20]);
        assert!((1..=5).contains(&reports), "{reports}");
    }

    #[test]
    fn a_download_that_stands_still_fails_and_leaves_nothing() {
        let dir = TempDir::new();
        let start = Instant::now();
        let result = Internet::default().download(&server(1000), "test", &dir.0.join("f"), &mut |_, _| {});
        assert!(result.is_err() && start.elapsed() < Duration::from_secs(3), "{result:?} after {:?}", start.elapsed());
        assert!(!dir.0.join("f").exists());
    }

    #[test]
    fn a_download_that_cannot_be_written_ends_with_the_reason() {
        let dir = TempDir::new();
        let result = Internet::default().download(&server(1 << 20), "test", &dir.0.join("gone").join("f"), &mut |_, _| {});
        assert!(result.is_err());
        #[cfg(windows)] // the installer from last time is still open
        {
            use std::os::windows::fs::OpenOptionsExt;
            let file = dir.0.join("f");
            let _held = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(0).open(&file).unwrap();
            assert!(Internet::default().download(&server(1 << 20), "test", &file, &mut |_, _| {}).is_err());
        }
    }
}
