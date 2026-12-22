//! Running helper programs: hidden, with a time limit, stoppable. [`Programs`] can be replaced in tests.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const MAX_OUTPUT: u64 = 30 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Debug)]
pub struct Run {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub timeout: Duration,
    /// Standard output goes into this file (of any size) instead of being returned.
    pub into: Option<PathBuf>,
}

impl Run {
    pub fn new<S: Into<String>>(program: impl Into<PathBuf>, args: impl IntoIterator<Item = S>, timeout: Duration) -> Self {
        Self { program: program.into(), args: args.into_iter().map(Into::into).collect(), timeout, into: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunError {
    Cancelled,
    TimedOut,
    TooMuchOutput,
    /// Could not be started, or ended with an error.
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

fn spawn(run: &Run) -> Result<Child, RunError> {
    let mut command = Command::new(&run.program);
    command.args(&run.args).stdin(Stdio::null()).stderr(Stdio::piped());
    match &run.into {
        Some(file) => command.stdout(std::fs::File::create(file).map_err(failed)?),
        None => command.stdout(Stdio::piped()),
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map_err(failed)
}

/// Both pipes are read on their own threads so the program never waits for us. The threads are never joined:
/// a grandchild may keep a pipe open after the program itself was ended.
fn read_pipes(child: &mut Child) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut errors) = child.stderr.take() {
        std::thread::spawn(move || std::io::copy(&mut errors, &mut std::io::sink()));
    }
    match child.stdout.take() {
        Some(output) => {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                // One byte more than allowed tells "too much" apart. A read error leaves what arrived
                let _ = output.take(MAX_OUTPUT + 1).read_to_end(&mut bytes);
                let _ = sender.send(bytes);
            });
        }
        None => {
            let _ = sender.send(Vec::new());
        }
    }
    receiver
}

fn wait(child: &mut Child, pipe: &Receiver<Vec<u8>>, timeout: Duration, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
    let started = Instant::now();
    let mut output = None;
    loop {
        if stop() {
            return Err(RunError::Cancelled);
        }
        if started.elapsed() >= timeout {
            return Err(RunError::TimedOut);
        }
        if output.is_none() {
            match pipe.recv_timeout(POLL) {
                Ok(bytes) if bytes.len() as u64 > MAX_OUTPUT => return Err(RunError::TooMuchOutput),
                Ok(bytes) => output = Some(bytes),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Err(failed("output lost")),
            }
        }
        match child.try_wait().map_err(failed)? {
            Some(status) if status.success() => return Ok(output.unwrap_or_default()),
            Some(status) => return Err(failed(format!("ended with {status}"))),
            None => std::thread::sleep(POLL),
        }
    }
}

impl Programs for SystemPrograms {
    fn run(&self, run: &Run, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
        if stop() {
            return Err(RunError::Cancelled);
        }
        let mut child = spawn(run)?;
        let pipe = read_pipes(&mut child);
        let result = wait(&mut child, &pipe, run.timeout, stop);
        if result.is_err() {
            // Fails when it has ended already, which is fine
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }
}
