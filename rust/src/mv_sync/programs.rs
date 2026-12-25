//! Running helper programs: hidden, with a time limit, stoppable. [`Programs`] can be replaced in tests.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const MAX_OUTPUT: usize = 30 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(10);
/// Of what a program says about an error, the end is enough.
const MAX_REASON: usize = 400;

#[derive(Clone, Debug)]
pub struct Run {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub timeout: Duration,
    /// The program is ended when it says more than so many bytes.
    pub limit: usize,
    /// Where the program gets a folder of its own for temporary files, which is removed afterwards. yt-dlp.exe unpacks
    /// 30 MB at every start, and leaves them behind when it is ended.
    pub temp: Option<PathBuf>,
}

impl Run {
    pub fn new<S: Into<String>>(program: impl Into<PathBuf>, args: impl IntoIterator<Item = S>, timeout: Duration) -> Self {
        Self { program: program.into(), args: args.into_iter().map(Into::into).collect(), timeout, limit: MAX_OUTPUT, temp: None }
    }

    /// Whether this failure comes from yt-dlp. Python is there without it more often than with it.
    pub(super) fn is_said_by_yt_dlp(&self, reason: &str) -> bool {
        self.args.first().is_none_or(|a| a != "-m") || reason.contains("ERROR: ")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunError {
    Cancelled,
    TimedOut,
    /// With what there was until then.
    TooMuchOutput(Vec<u8>),
    /// There is no such program.
    Missing,
    /// Could not be started, or ended with an error: with what it said about it.
    Failed(String),
}

pub trait Programs: Send + Sync {
    /// Returns the standard output. `stop` is asked all the time; once true the program is ended.
    fn run(&self, run: &Run, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError>;
}

pub struct SystemPrograms;

fn failed(err: impl std::fmt::Display) -> RunError {
    RunError::Failed(err.to_string())
}

/// The folder for temporary files of one run.
struct Temp(PathBuf);

impl Temp {
    /// `None`: then the program uses the one of the computer, as any other.
    fn new(parent: &Path) -> Option<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = parent.join(format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).ok().map(|()| Self(dir))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let is_gone = |dir: &Path| std::fs::remove_dir_all(dir).is_ok() || !dir.exists();
        let dir = std::mem::take(&mut self.0);
        if is_gone(&dir) {
            return;
        }
        // What the ended program has started itself holds its files until it notices. When this program closes before
        // that, the next start removes them
        std::thread::spawn(move || (0..60).any(|_| {
            std::thread::sleep(Duration::from_secs(1));
            is_gone(&dir)
        }));
    }
}

fn spawn(run: &Run, temp: Option<&Temp>) -> Result<Child, RunError> {
    let mut command = Command::new(&run.program);
    command.args(&run.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    if let Some(Temp(dir)) = temp {
        command.env("TMP", dir).env("TEMP", dir);
    }
    command.spawn().map_err(|err| if err.kind() == ErrorKind::NotFound { RunError::Missing } else { failed(err) })
}

/// The end of what comes, once it has ended.
fn last_words(mut errors: impl Read + Send + 'static) -> Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut end, mut piece) = (Vec::new(), [0; 4096]);
        while let Ok(n @ 1..) = errors.read(&mut piece) {
            end.extend_from_slice(&piece[..n]);
            end.drain(..end.len().saturating_sub(MAX_REASON));
        }
        let _ = sender.send(String::from_utf8_lossy(&end).trim().to_string());
    });
    receiver
}

/// Both pipes are read on their own threads (see also `last_words`) so the program never waits for us. The threads are never joined:
/// a grandchild may keep a pipe open after the program itself was ended. The output arrives in pieces. Once nobody takes
/// them the pipe is closed, or else yt-dlp.exe, which starts itself a second time, would go on with a download that is
/// not wanted any more.
fn read_output(child: &mut Child) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut output) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut piece = vec![0; 64 * 1024];
            loop {
                match output.read(&mut piece) {
                    Err(err) if err.kind() == ErrorKind::Interrupted => {}
                    // A read error leaves what arrived
                    Ok(0) | Err(_) => break,
                    Ok(n) if sender.send(piece[..n].to_vec()).is_err() => break,
                    Ok(_) => {}
                }
            }
        });
    }
    receiver
}

fn wait(child: &mut Child, pipe: &Receiver<Vec<u8>>, errors: Option<Receiver<String>>, run: &Run, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
    let started = Instant::now();
    let (mut output, mut is_whole) = (Vec::new(), false);
    loop {
        if stop() {
            return Err(RunError::Cancelled);
        }
        if started.elapsed() >= run.timeout {
            return Err(RunError::TimedOut);
        }
        if !is_whole {
            match pipe.recv_timeout(POLL) {
                Ok(piece) => {
                    output.extend(piece);
                    if output.len() > run.limit {
                        return Err(RunError::TooMuchOutput(output));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => is_whole = true,
            }
            continue;
        }
        match child.try_wait().map_err(failed)? {
            Some(status) if status.success() => return Ok(output),
            Some(status) => {
                // Something it has started may keep the pipe open
                let said = errors.and_then(|e| e.recv_timeout(Duration::from_millis(500)).ok()).unwrap_or_default();
                return Err(failed(format!("{status}: {said}")));
            }
            None => std::thread::sleep(POLL),
        }
    }
}

impl Programs for SystemPrograms {
    fn run(&self, run: &Run, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
        if stop() {
            return Err(RunError::Cancelled);
        }
        let temp = run.temp.as_deref().and_then(Temp::new);
        let mut child = spawn(run, temp.as_ref())?;
        let errors = child.stderr.take().map(last_words);
        let pipe = read_output(&mut child);
        let result = wait(&mut child, &pipe, errors, run, stop);
        if result.is_err() {
            // Fails when it has ended already, which is fine
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }
}
