//! Child processes, each logged at `debug` as it starts and as it ends (ADR 0146): its program,
//! its arguments, and its working directory, never its environment, which holds the token of the
//! askpass bridge; then its exit code or signal, or, dropped while it runs, whether it was killed
//! or left running.

use std::ffi::OsStr;
use std::io;
use std::ops::{Deref, DerefMut};
use std::os::unix::process::ExitStatusExt as _;
use std::process::{ExitStatus, Output};

use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;

/// Starts `command` and logs its program, its arguments, and its working directory, with its
/// pid, or why it did not start.
///
/// # Errors
///
/// The error of [`Command::spawn`].
pub fn spawn(command: &mut Command) -> io::Result<Child> {
    let spawned = command.spawn();
    let std = command.as_std();
    let program = std.get_program();
    let args: Vec<&OsStr> = std.get_args().collect();
    let dir = std.get_current_dir().map(tracing::field::debug);
    match spawned {
        Ok(inner) => {
            let pid = inner.id();
            tracing::debug!(pid, ?program, ?args, dir, "spawned");
            Ok(Child {
                inner,
                pid,
                killed: command.get_kill_on_drop(),
                logged: false,
            })
        }
        Err(error) => {
            tracing::debug!(?program, ?args, dir, %error, "cannot spawn");
            Err(error)
        }
    }
}

/// A [`tokio::process::Child`] that logs how it ended: once its status is known, or once it is
/// dropped while it runs.
#[derive(Debug)]
pub struct Child {
    inner: tokio::process::Child,
    /// Kept for the line of its end, when the child no longer tells it.
    pid: Option<u32>,
    /// Dropped while it runs, it is killed: by `kill_on_drop`, or by [`Child::start_kill`].
    killed: bool,
    /// Its end is in the log.
    logged: bool,
}

impl Child {
    /// [`tokio::process::Child::wait`], which logs how it ended. Cancel-safe.
    ///
    /// # Errors
    ///
    /// The error of waiting for it.
    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        let status = self.inner.wait().await?;
        self.ended(status);
        Ok(status)
    }

    /// [`tokio::process::Child::try_wait`], which logs how it ended.
    ///
    /// # Errors
    ///
    /// The error of asking whether it ended.
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let status = self.inner.try_wait()?;
        if let Some(status) = status {
            self.ended(status);
        }
        Ok(status)
    }

    /// [`tokio::process::Child::start_kill`], after which a drop logs it as killed.
    ///
    /// # Errors
    ///
    /// The error of sending SIGKILL.
    pub fn start_kill(&mut self) -> io::Result<()> {
        self.inner.start_kill()?;
        self.killed = true;
        Ok(())
    }

    /// [`tokio::process::Child::kill`], which logs how it ended.
    ///
    /// # Errors
    ///
    /// The error of sending SIGKILL or of waiting for it.
    pub async fn kill(&mut self) -> io::Result<()> {
        self.start_kill()?;
        self.wait().await.map(drop)
    }

    /// [`tokio::process::Child::wait_with_output`], which logs how it ended.
    ///
    /// # Errors
    ///
    /// The error of waiting for it or of reading its output.
    pub async fn wait_with_output(mut self) -> io::Result<Output> {
        let mut out = self.inner.stdout.take();
        let mut err = self.inner.stderr.take();
        let (status, stdout, stderr) =
            tokio::try_join!(self.wait(), read_all(out.as_mut()), read_all(err.as_mut()))?;
        Ok(Output {
            status,
            stdout,
            stderr,
        })
    }

    fn ended(&mut self, status: ExitStatus) {
        if !self.logged {
            self.logged = true;
            tracing::debug!(
                pid = self.pid,
                code = status.code(),
                signal = status.signal(),
                "exited"
            );
        }
    }
}

async fn read_all(pipe: Option<&mut (impl AsyncRead + Unpin)>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(pipe) = pipe {
        pipe.read_to_end(&mut bytes).await?;
    }
    Ok(bytes)
}

impl Deref for Child {
    type Target = tokio::process::Child;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl DerefMut for Child {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.inner
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        if self.logged || matches!(self.try_wait(), Ok(Some(_))) {
            return;
        }
        if self.killed {
            tracing::debug!(pid = self.pid, "dropped and killed");
        } else {
            tracing::debug!(pid = self.pid, "dropped and left running");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Stdio;
    use std::sync::{Arc, Mutex};

    use tracing::subscriber::DefaultGuard;

    use super::*;

    /// What the events of this thread wrote, until the guard is dropped.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl Log {
        fn start() -> (Self, DefaultGuard) {
            let log = Self::default();
            let writer = log.clone();
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::DEBUG)
                .with_ansi(false)
                .with_writer(move || writer.clone())
                .finish();
            (log, tracing::subscriber::set_default(subscriber))
        }

        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

    impl io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn sh(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[tokio::test]
    async fn logs_the_command_and_its_end_once_but_never_its_environment() {
        let (log, _guard) = Log::start();
        let mut command = sh("exit 3");
        command
            .arg("a b")
            .current_dir("/")
            .env("NOC_TEST_SECRET", "hunter2");
        let mut child = spawn(&mut command).unwrap();
        let pid = child.id().unwrap();
        assert_eq!(child.wait().await.unwrap().code(), Some(3));
        assert_eq!(child.try_wait().unwrap().unwrap().code(), Some(3));
        drop(child);
        let text = log.text();
        let started =
            format!(r#"spawned pid={pid} program="/bin/sh" args=["-c", "exit 3", "a b"] dir="/""#);
        assert!(text.contains(&started), "{text}");
        assert_eq!(
            text.matches(&format!("exited pid={pid} code=3\n")).count(),
            1,
            "{text}"
        );
        assert!(
            !text.contains("hunter2") && !text.contains("NOC_TEST_SECRET"),
            "{text}"
        );
        assert_eq!(text.lines().count(), 2, "{text}");
    }

    #[tokio::test]
    async fn logs_a_program_that_cannot_start() {
        let (log, _guard) = Log::start();
        let error = spawn(Command::new("/nonexistent/noc-test").arg("-x")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let text = log.text();
        assert!(
            text.contains(r#"cannot spawn program="/nonexistent/noc-test" args=["-x"] error="#),
            "{text}"
        );
    }

    #[tokio::test]
    async fn output_is_read_whole_and_its_end_logged_once() {
        let (log, _guard) = Log::start();
        let mut command = sh("echo out; echo err >&2; exit 1");
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = spawn(&mut command).unwrap();
        let pid = child.id().unwrap();
        let output = child.wait_with_output().await.unwrap();
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(
            (&output.stdout[..], &output.stderr[..]),
            (&b"out\n"[..], &b"err\n"[..])
        );
        let text = log.text();
        assert_eq!(
            text.matches(&format!("exited pid={pid} code=1\n")).count(),
            1,
            "{text}"
        );
        assert!(!text.contains("dropped"), "{text}");
    }

    #[tokio::test]
    async fn logs_a_kill_and_a_drop_while_it_runs() {
        let (log, _guard) = Log::start();
        let mut child = spawn(&mut sh("exec sleep 30")).unwrap();
        let killed = child.id().unwrap();
        child.kill().await.unwrap();
        drop(child);
        let child = spawn(sh("exec sleep 30").kill_on_drop(true)).unwrap();
        let dropped = child.id().unwrap();
        drop(child);
        // cat ends once its input closes, as the child drops.
        let child = spawn(Command::new("cat").stdin(Stdio::piped())).unwrap();
        let left = child.id().unwrap();
        drop(child);
        let text = log.text();
        assert!(
            text.contains(&format!("exited pid={killed} signal=9\n")),
            "{text}"
        );
        assert!(
            text.contains(&format!("dropped and killed pid={dropped}\n")),
            "{text}"
        );
        assert!(
            text.contains(&format!("dropped and left running pid={left}\n")),
            "{text}"
        );
    }
}
