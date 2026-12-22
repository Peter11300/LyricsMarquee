//! What several tests need.

/// Letters as the system draws them.
#[cfg(target_os = "macos")]
pub fn letters(lang: &str) -> crate::mac::letters::Letters {
    crate::mac::letters::Letters::new(lang)
}
#[cfg(windows)]
pub fn letters(lang: &str) -> crate::win::letters::Letters {
    crate::win::letters::Letters::new(lang).unwrap()
}

use crate::http::{Http, Progress, Request, Response};
use crate::types::{Cancel, Error};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Numbers from 0 to `max` that look random and are the same in every run.
pub fn random(seed: u64) -> impl FnMut(f64) -> f64 {
    let mut state = seed;
    move |max| {
        state = state * 48271 % 2147483647;
        state as f64 / 2147483647.0 * max
    }
}

type Answer = dyn Fn(&str) -> Result<Response, Error> + Send + Sync;

/// Answers in place of the internet and remembers what was asked for.
pub struct FakeHttp {
    answer: Box<Answer>,
    pub calls: Mutex<Vec<String>>,
}

impl FakeHttp {
    pub fn new(answer: impl Fn(&str) -> Result<Response, Error> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self { answer: Box::new(answer), calls: Mutex::default() })
    }
    pub fn count(&self, part: &str) -> usize {
        self.calls.lock().unwrap().iter().filter(|url| url.contains(part)).count()
    }
}

pub fn answer(status: u16, body: impl Into<String>) -> Result<Response, Error> {
    Ok(Response { status, headers: Vec::new(), body: body.into().into_bytes() })
}

impl Http for FakeHttp {
    fn send(&self, request: &Request, cancel: &Cancel) -> Result<Response, Error> {
        cancel.check()?;
        self.calls.lock().unwrap().push(request.url.clone());
        let answer = (self.answer)(&request.url)?;
        if answer.body.len() as u64 > request.max_bytes {
            return Err(Error::Failed("Answer too large".into()));
        }
        Ok(answer)
    }
    fn download(&self, _: &str, _: &str, _: &Path, _: Progress) -> Result<(), Error> {
        Err(Error::Failed("not in tests".into()))
    }
}
