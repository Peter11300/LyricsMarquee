//! Running helper programs: hidden, with a time limit, stoppable. [`Programs`] can be replaced in tests.

use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const MAX_OUTPUT: usize = 30 * 1024 * 1024;
const POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Debug)]
pub struct Run {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub timeout: Duration,
    /// The program is ended when it says more than so many bytes.
    pub limit: usize,
}

impl Run {
    pub fn new<S: Into<String>>(program: impl Into<PathBuf>, args: impl IntoIterator<Item = S>, timeout: Duration) -> Self {
        Self { program: program.into(), args: args.into_iter().map(Into::into).collect(), timeout, limit: MAX_OUTPUT }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunError {
    Cancelled,
    TimedOut,
    /// With what there was until then.
    TooMuchOutput(Vec<u8>),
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
    command.args(&run.args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map_err(failed)
}

/// Both pipes are read on their own threads so the program never waits for us. The threads are never joined:
/// a grandchild may keep a pipe open after the program itself was ended. The output arrives in pieces. Once nobody takes
/// them the pipe is closed, or else yt-dlp.exe, which starts itself a second time, would go on with a download that is
/// not wanted any more.
fn read_pipes(child: &mut Child) -> Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut errors) = child.stderr.take() {
        std::thread::spawn(move || std::io::copy(&mut errors, &mut std::io::sink()));
    }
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

fn wait(child: &mut Child, pipe: &Receiver<Vec<u8>>, run: &Run, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, RunError> {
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
        let result = wait(&mut child, &pipe, run, stop);
        if result.is_err() {
            // Fails when it has ended already, which is fine
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }
}
