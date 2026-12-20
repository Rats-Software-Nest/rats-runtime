//! Supervisão de processos em uma thread de fundo.

use crate::Request;
use std::{
    io,
    process::{Child, Command, ExitStatus},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Como terminou um processo supervisionado.
#[derive(Debug)]
pub enum ProcessExit {
    /// O processo terminou sozinho.
    Exited(ExitStatus),
    /// O pedido foi cancelado; o grupo foi encerrado e recolhido.
    Cancelled,
    /// O prazo expirou; o grupo foi encerrado e recolhido.
    TimedOut,
}

/// Executa um comando com as configurações de entrada e saída escolhidas pelo chamador.
///
/// O prazo conta a partir do spawn. No Unix, o filho lidera um grupo próprio:
/// cancelamento e prazo encerram o grupo inteiro. No Linux e no macOS, ao fim
/// normal, os descendentes que restarem no grupo também são encerrados. Em outras plataformas, apenas o
/// filho direto é encerrado.
///
/// No Unix o filho roda num grupo em segundo plano: configure `stdin` com
/// `Stdio::null()` ou um arquivo. Um processo que tente ler o terminal recebe
/// `SIGTTIN` e fica parado até o cancelamento ou o prazo.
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

/// Processos de uma aplicação ou de uma view.
///
/// Chame `shutdown` antes de descartar recursos usados pelos callbacks. Os callbacks
/// devem enviar resultados sem bloquear, por exemplo com `try_send`. Cada callback
/// recebe o [`Request`] do seu processo; compare-o com o pedido atual usando
/// [`Request::accepts`] para descartar respostas antigas.
#[derive(Default)]
pub struct Processes {
    running: Vec<(Request, JoinHandle<()>)>,
}

impl Processes {
    /// Inicia um processo supervisionado e devolve o pedido que o identifica.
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

    /// Recolhe as threads de processos que já terminaram.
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

    /// Quantidade de processos ainda acompanhados, incluindo os que terminaram
    /// e ainda não foram recolhidos por [`Processes::reap`].
    pub fn len(&self) -> usize {
        self.running.len()
    }

    /// Indica se não há processos acompanhados.
    pub fn is_empty(&self) -> bool {
        self.running.is_empty()
    }

    /// Cancela todos os processos e espera as threads e os callbacks terminarem.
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
        if child.has_exited()? {
            return child.collect().map(ProcessExit::Exited);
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
    /// Informa se o filho terminou sem recolhê-lo, para que o grupo ainda possa
    /// ser limpo com segurança: enquanto o líder não é recolhido, o PID e o grupo
    /// não podem ser reaproveitados.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn has_exited(&mut self) -> io::Result<bool> {
        let pid = libc::id_t::try_from(self.0.id()).map_err(io::Error::other)?;
        // SAFETY: `info` é zerado e válido para escrita; WNOWAIT mantém o filho sem recolher.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let status = unsafe {
            libc::waitid(
                libc::P_PID,
                pid,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if status == -1 {
            return Err(io::Error::last_os_error());
        }
        // Com WNOHANG, o PID do siginfo fica zero enquanto o filho não terminou.
        #[cfg(target_os = "linux")]
        let exited = unsafe { info.si_pid() } != 0;
        #[cfg(target_os = "macos")]
        let exited = info.si_pid != 0;
        Ok(exited)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    fn has_exited(&mut self) -> io::Result<bool> {
        Ok(self.0.try_wait()?.is_some())
    }

    /// Recolhe um filho que já terminou. No Linux e no macOS, encerra antes os
    /// descendentes que ficaram no grupo, para que nenhum subprocesso sobreviva
    /// ao pedido.
    fn collect(&mut self) -> io::Result<ExitStatus> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        self.kill_group_remnants();
        self.0.wait()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn kill_group_remnants(&self) {
        let Ok(group) = i32::try_from(self.0.id()) else {
            return;
        };
        // O líder terminou mas ainda não foi recolhido, então o grupo não pode ter
        // sido reaproveitado. ESRCH é esperado quando não sobrou ninguém.
        unsafe {
            libc::kill(-group, libc::SIGKILL);
        }
    }

    /// Encerra o filho (no Unix, o grupo inteiro) e o recolhe.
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
        // O filho foi criado como líder do próprio grupo e ainda não foi recolhido.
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
        wait_for(&started);
        request.cancel();
        jobs.shutdown();
        thread::sleep(Duration::from_millis(450));
        assert!(!survived.exists());
    }

    #[cfg(unix)]
    fn wait_for(path: &std::path::Path) {
        let beginning = Instant::now();
        while !path.exists() && beginning.elapsed() < Duration::from_secs(2) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(path.exists(), "{} não apareceu", path.display());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn normal_exit_stops_leftover_descendants() {
        use std::sync::mpsc;
        let folder = tempfile::tempdir().unwrap();
        let started = folder.path().join("started");
        let survived = folder.path().join("survived");
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg("(sleep 0.3; printf alive > \"$2\") & printf ready > \"$1\"")
            .arg("rats-test")
            .arg(&started)
            .arg(&survived);
        let (send, receive) = mpsc::channel();
        let handle = supervise(
            command,
            Request::default(),
            Some(Duration::from_secs(3)),
            move |exit| send.send(exit).unwrap(),
        )
        .unwrap();
        let exit = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(exit.unwrap(), ProcessExit::Exited(status) if status.success()));
        handle.join().unwrap();
        assert!(started.exists());
        thread::sleep(Duration::from_millis(450));
        assert!(!survived.exists());
    }

    #[test]
    fn spawn_failures_reach_the_callback() {
        use std::sync::mpsc;
        let (send, receive) = mpsc::channel();
        let handle = supervise(
            Command::new("rats-no-such-command"),
            Request::default(),
            None,
            move |exit| send.send(exit.map(|_| ()).map_err(|e| e.kind())).unwrap(),
        )
        .unwrap();
        handle.join().unwrap();
        assert_eq!(receive.recv().unwrap(), Err(io::ErrorKind::NotFound));
    }

    #[cfg(unix)]
    #[test]
    fn completion_is_reported_and_reaped() {
        use std::sync::mpsc;
        let (send, receive) = mpsc::channel();
        let mut jobs = Processes::default();
        let mut command = Command::new("sh");
        command.arg("-c").arg("exit 3");
        let request = jobs
            .start(
                command,
                Some(Duration::from_secs(3)),
                move |response, exit| {
                    send.send((response, exit.unwrap())).unwrap();
                },
            )
            .unwrap();
        let (response, exit) = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(request.accepts(&response));
        assert!(matches!(exit, ProcessExit::Exited(status) if status.code() == Some(3)));
        let beginning = Instant::now();
        while !jobs.is_empty() && beginning.elapsed() < Duration::from_secs(2) {
            jobs.reap();
            thread::sleep(Duration::from_millis(5));
        }
        assert!(jobs.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_stale_response_does_not_replace_the_current_result() {
        use std::sync::mpsc;
        let folder = tempfile::tempdir().unwrap();
        let release = folder.path().join("release");
        let (send, receive) = mpsc::channel();
        let mut jobs = Processes::default();

        // O primeiro pedido termina depois do segundo, como uma resposta atrasada.
        let mut slow = Command::new("sh");
        slow.arg("-c")
            .arg("while [ ! -e \"$1\" ]; do sleep 0.01; done; printf old")
            .arg("rats-test")
            .arg(&release)
            .stdout(std::process::Stdio::null());
        let old_send = send.clone();
        let old = jobs
            .start(slow, Some(Duration::from_secs(3)), move |response, exit| {
                old_send.send(("old", response, exit.is_ok())).unwrap();
            })
            .unwrap();

        // A aplicação troca de pedido: cancela o anterior apenas logicamente e inicia outro.
        let mut fast = Command::new("true");
        fast.stdin(std::process::Stdio::null());
        let current = jobs
            .start(fast, Some(Duration::from_secs(3)), move |response, exit| {
                send.send(("new", response, exit.is_ok())).unwrap();
            })
            .unwrap();
        assert!(!current.accepts(&old));

        let mut accepted = Vec::new();
        let (label, response, ok) = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(ok);
        if current.accepts(&response) {
            accepted.push(label);
        }
        std::fs::write(&release, "").unwrap();
        let (label, response, ok) = receive.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(ok);
        if current.accepts(&response) {
            accepted.push(label);
        }
        assert_eq!(accepted, ["new"]);
        jobs.shutdown();
        assert!(jobs.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn shutdown_cancels_and_waits_for_callbacks() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let finished = Arc::new(AtomicUsize::new(0));
        let mut jobs = Processes::default();
        for _ in 0..3 {
            let mut command = Command::new("sleep");
            command.arg("5");
            let finished = finished.clone();
            jobs.start(command, None, move |_, exit| {
                assert!(matches!(exit.unwrap(), ProcessExit::Cancelled));
                finished.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
        }
        let beginning = Instant::now();
        jobs.shutdown();
        assert!(beginning.elapsed() < Duration::from_secs(2));
        assert_eq!(finished.load(Ordering::SeqCst), 3);
        assert!(jobs.is_empty());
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
