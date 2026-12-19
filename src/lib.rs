//! Atualização, desenho e mensagens independentes do backend.

#[cfg(feature = "desktop-notifications")]
pub mod desktop;
pub mod process;
use ratatui::{Frame, Terminal, backend::Backend};
use rats_core::{Application, Update};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    time::{Duration, Instant},
};

/// Eventos entregues à aplicação pelo runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event<M> {
    Input(rats_input::Event),
    Tick,
    Message(M),
}

/// Operações de clipboard pedidas pela aplicação depois de processar a entrada.
pub enum Clipboard {
    Read,
    Write(String),
}

/// Uma imagem RGBA em coordenadas de células, por cima da interface Ratatui.
#[derive(Clone, Debug)]
pub struct RasterLayer {
    pub area: ratatui::layout::Rect,
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
}

impl RasterLayer {
    pub fn new(
        area: ratatui::layout::Rect,
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
    ) -> Option<Self> {
        let size = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if area.is_empty() || size == 0 || rgba.len() != size {
            return None;
        }
        Some(Self {
            area,
            width,
            height,
            rgba,
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn rgba(&self) -> &Arc<[u8]> {
        &self.rgba
    }
}

/// Uma aplicação com uma interface Ratatui compartilhada.
pub trait View<M>: Application<Event = Event<M>> {
    fn draw(&self, frame: &mut Frame<'_>);

    /// Camadas opcionais para backends que oferecem composição de pixels.
    fn raster_layers(&self) -> Vec<RasterLayer> {
        Vec::new()
    }

    fn take_clipboard_request(&mut self) -> Option<Clipboard> {
        None
    }

    /// Permite que um diálogo de confirmação adie o encerramento solicitado pela janela.
    fn allow_window_close(&self) -> bool {
        true
    }

    fn shutdown(&mut self) {}
}

type Wake = Arc<dyn Fn() + Send + Sync>;
type WakeSlot = Arc<Mutex<Option<Wake>>>;

/// Remetente que acorda o backend depois de enfileirar uma mensagem.
#[derive(Clone)]
pub struct NotifyingSender<M> {
    sender: SyncSender<M>,
    wake: WakeSlot,
}

impl<M> NotifyingSender<M> {
    pub fn try_send(&self, message: M) -> Result<(), TrySendError<M>> {
        self.sender.try_send(message)?;
        let wake = self.wake.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(wake) = wake {
            wake();
        }
        Ok(())
    }
}

/// Identidade e cancelamento cooperativo de um pedido em segundo plano.
#[derive(Clone, Debug)]
pub struct Request(Arc<std::sync::atomic::AtomicBool>);

impl Default for Request {
    fn default() -> Self {
        Self(Arc::new(std::sync::atomic::AtomicBool::new(false)))
    }
}

impl Request {
    pub fn cancel(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Verifica se uma resposta pertence ao pedido atual e ainda é válida.
    pub fn accepts(&self, response: &Self) -> bool {
        Arc::ptr_eq(&self.0, &response.0) && !self.is_cancelled()
    }
}

/// Estado do ciclo, dirigido pelo terminal ou pelo loop gráfico.
pub struct Runtime<A: View<M>, M> {
    app: A,
    messages: Receiver<M>,
    wake: WakeSlot,
    budget: NonZeroUsize,
    tick_interval: Duration,
    last_tick: Instant,
    dirty: bool,
    exiting: bool,
}

impl<A: View<M>, M> Runtime<A, M> {
    /// Cria uma fila limitada. Produtores podem usar [SyncSender::try_send].
    pub fn new(app: A, tick_interval: Duration, capacity: NonZeroUsize) -> (Self, SyncSender<M>) {
        let (sender, messages) = mpsc::sync_channel(capacity.get());
        (
            Self {
                app,
                messages,
                wake: Arc::default(),
                budget: capacity,
                tick_interval: tick_interval.max(Duration::from_millis(1)),
                last_tick: Instant::now(),
                dirty: true,
                exiting: false,
            },
            sender,
        )
    }

    /// Variante de `new` para produtores que podem sinalizar o loop gráfico.
    pub fn new_notifying(
        app: A,
        tick_interval: Duration,
        capacity: NonZeroUsize,
    ) -> (Self, NotifyingSender<M>) {
        let (runtime, sender) = Self::new(app, tick_interval, capacity);
        let wake = runtime.wake.clone();
        (runtime, NotifyingSender { sender, wake })
    }

    pub fn set_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(wake));
    }

    pub fn dispatch(&mut self, event: Event<M>) {
        if self.exiting {
            return;
        }
        match self.app.update(event) {
            Update::Idle => {}
            Update::Draw => self.dirty = true,
            Update::Exit => self.stop(),
        }
    }

    pub fn take_clipboard_request(&mut self) -> Option<Clipboard> {
        if self.exiting {
            return None;
        }
        self.app.take_clipboard_request()
    }

    pub fn raster_layers(&self) -> Vec<RasterLayer> {
        self.app.raster_layers()
    }

    /// Informa a aplicação do pedido de fechamento e aplica sua política.
    pub fn request_window_close(&mut self) {
        self.dispatch(Event::Input(rats_input::Event::Close));
        if !self.exiting && self.app.allow_window_close() {
            self.stop();
        }
    }

    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    pub fn advance(&mut self, now: Instant) {
        for _ in 0..self.budget.get() {
            if self.exiting {
                return;
            }
            let Ok(message) = self.messages.try_recv() else {
                break;
            };
            self.dispatch(Event::Message(message));
        }
        if now.saturating_duration_since(self.last_tick) >= self.tick_interval {
            self.last_tick = now;
            self.dispatch(Event::Tick);
        }
    }

    pub fn draw<B: Backend>(&mut self, terminal: &mut Terminal<B>) -> Result<(), B::Error> {
        self.draw_with(terminal, |_| {})
    }

    /// Desenha a aplicação e permite ao backend adicionar camadas no mesmo quadro.
    pub fn draw_with<B: Backend>(
        &mut self,
        terminal: &mut Terminal<B>,
        overlay: impl FnOnce(&mut Frame<'_>),
    ) -> Result<(), B::Error> {
        if self.dirty && !self.exiting {
            terminal.draw(|frame| {
                self.app.draw(frame);
                overlay(frame);
            })?;
            self.dirty = false;
        }
        Ok(())
    }

    pub fn needs_draw(&self) -> bool {
        self.dirty && !self.exiting
    }
    pub fn exiting(&self) -> bool {
        self.exiting
    }

    pub fn stop(&mut self) {
        if !self.exiting {
            self.exiting = true;
            self.app.shutdown();
        }
    }

    /// Limite de espera do backend para ticks e mensagens.
    pub fn wait_time(&self) -> Duration {
        self.tick_interval
            .saturating_sub(self.last_tick.elapsed())
            .min(Duration::from_millis(16))
    }
}

impl<A: View<M>, M> Drop for Runtime<A, M> {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_cancelled_or_unrelated_requests() {
        let current = Request::default();
        assert!(current.accepts(&current.clone()));
        assert!(!current.accepts(&Request::default()));
        current.cancel();
        assert!(!current.accepts(&current.clone()));
    }
    use ratatui::{backend::TestBackend, widgets::Paragraph};
    use rats_core::AppInfo;

    struct App(u8);
    impl Application for App {
        type Event = Event<u8>;
        fn info(&self) -> AppInfo {
            AppInfo {
                id: "test",
                name: "Test",
                version: "0",
            }
        }
        fn update(&mut self, event: Self::Event) -> Update {
            match event {
                Event::Message(n) => {
                    self.0 = n;
                    Update::Draw
                }
                Event::Input(rats_input::Event::Close) if self.0 != 9 => Update::Exit,
                _ => Update::Idle,
            }
        }
    }
    impl View<u8> for App {
        fn allow_window_close(&self) -> bool {
            self.0 != 9
        }

        fn draw(&self, frame: &mut Frame<'_>) {
            frame.render_widget(Paragraph::new(self.0.to_string()), frame.area());
        }
    }

    #[test]
    fn lets_a_view_defer_window_close() {
        let (mut runtime, _) = Runtime::new(App(9), Duration::from_secs(1), NonZeroUsize::MIN);
        runtime.request_window_close();
        assert!(!runtime.exiting());
    }

    #[test]
    fn renders_messages_and_stops_after_close() {
        let (mut runtime, sender) = Runtime::new(App(0), Duration::from_secs(1), NonZeroUsize::MIN);
        let mut terminal = Terminal::new(TestBackend::new(2, 1)).unwrap();
        sender.send(7).unwrap();
        runtime.advance(Instant::now());
        runtime.draw(&mut terminal).unwrap();
        assert_eq!(terminal.backend().buffer()[(0, 0)].symbol(), "7");
        runtime.dispatch(Event::Input(rats_input::Event::Close));
        assert!(runtime.exiting());
    }
}
