//! Supervisão de processos em uma thread de fundo.

use crate::Request;
use std::{
    io,
    process::{Child, Command, ExitStatus},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[derive(Debug)]
pub enum ProcessExit {
    Exited(ExitStatus),
    Cancelled,
    TimedOut,
}

/// Executa um comando com as configurações de entrada e saída escolhidas pelo chamador.
///
/// O prazo conta a partir do spawn. No Unix, cancelamento e prazo encerram
/// o grupo do processo. Em outras plataformas, encerram o filho direto.
/// Use arquivos ou `Stdio::null` para saídas quando o chamador não vai drenar pipes.
pub fn supervise(
    mut command: Command,
    request: Request,
    timeout: Option<Duration>,
    on_exit: impl FnOnce(io::Result<ProcessExit>) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("rats-process".into())
        .spawn(move || {
            on_exit(wait(&mut command, &request, timeout));
        })
}

/// Processes owned by an application or a view. Call `shutdown` before dropping
/// resources needed by callbacks. Callbacks should send results without blocking.
#[derive(Default)]
pub struct Processes {
    running: Vec<(Request, JoinHandle<()>)>,
}

impl Processes {
    pub fn start(
        &mut self,
        command: Command,
        timeout: Option<Duration>,
        on_exit: impl FnOnce(Request, io::Result<ProcessExit>) + Send + 'static,
    ) -> io::Result<Request> {
        self.reap();
        let request = Request::default();
        let response = request.clone();
        let worker = supervise(command, request.clone(), timeout, move |exit| {
            on_exit(response, exit)
        })?;
        self.running.push((request.clone(), worker));
        Ok(request)
    }

    pub fn reap(&mut self) {
        while let Some(index) = self
            .running
            .iter()
            .position(|(_, worker)| worker.is_finished())
        {
            let (_, worker) = self.running.swap_remove(index);
            let _ = worker.join();
        }
    }

    /// Cancels all jobs and waits until their workers and callbacks have exited.
    pub fn shutdown(&mut self) {
        for (request, _) in &self.running {
            request.cancel();
        }
        for (_, worker) in self.running.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for Processes {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn wait(
    command: &mut Command,
    request: &Request,
    timeout: Option<Duration>,
) -> io::Result<ProcessExit> {
    if request.is_cancelled() {
        return Ok(ProcessExit::Cancelled);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = ChildGuard(command.spawn()?);
    let start = Instant::now();
    loop {
        if let Some(status) = child.0.try_wait()? {
            return Ok(ProcessExit::Exited(status));
        }
        if request.is_cancelled() {
            child.terminate()?;
            return Ok(ProcessExit::Cancelled);
        }
        if timeout.is_some_and(|timeout| start.elapsed() >= timeout) {
            child.terminate()?;
            return Ok(ProcessExit::TimedOut);
        }
        let poll = Duration::from_millis(15);
        thread::sleep(timeout.map_or(poll, |timeout| {
            poll.min(timeout.saturating_sub(start.elapsed()))
        }));
    }
}

struct ChildGuard(Child);

impl ChildGuard {
    fn terminate(&mut self) -> io::Result<()> {
        if let Err(error) = self.kill()
            && self.0.try_wait()?.is_none()
        {
            return Err(error);
        }
        self.0.wait().map(|_| ())
    }

    #[cfg(unix)]
    fn kill(&mut self) -> io::Result<()> {
        let group = i32::try_from(self.0.id()).map_err(io::Error::other)?;
        // The child was created as its own group leader and has not been reaped.
        let status = unsafe { libc::kill(-group, libc::SIGKILL) };
        if status == 0 {
            return Ok(());
        }
        self.0.kill()
    }

    #[cfg(not(unix))]
    fn kill(&mut self) -> io::Result<()> {
        self.0.kill()
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.terminate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_request_never_spawns() {
        let request = Request::default();
        request.cancel();
        assert!(matches!(
            wait(&mut Command::new("rats-no-such-command"), &request, None).unwrap(),
            ProcessExit::Cancelled
        ));
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_a_group_stops_its_descendants() {
        let folder = tempfile::tempdir().unwrap();
        let started = folder.path().join("started");
        let survived = folder.path().join("survived");
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg("(printf ready > \"$1\"; sleep 0.4; printf alive > \"$2\") & wait")
            .arg("rats-test")
            .arg(&started)
            .arg(&survived);
        let mut jobs = Processes::default();
        let request = jobs
            .start(command, Some(Duration::from_secs(3)), |_, exit| {
                assert!(matches!(exit.unwrap(), ProcessExit::Cancelled));
            })
            .unwrap();
        let beginning = Instant::now();
        while !started.exists() && beginning.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(started.exists());
        request.cancel();
        jobs.shutdown();
        thread::sleep(Duration::from_millis(450));
        assert!(!survived.exists());
    }

    #[cfg(unix)]
    #[test]
    fn ends_the_child_when_its_deadline_expires() {
        use std::{process::Stdio, sync::mpsc};
        let (send, receive) = mpsc::channel();
        let mut command = Command::new("sleep");
        command.arg("5").stdin(Stdio::null());
        let handle = supervise(
            command,
            Request::default(),
            Some(Duration::from_millis(20)),
            move |exit| send.send(exit).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            receive
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap(),
            ProcessExit::TimedOut
        ));
        handle.join().unwrap();
    }
}
