//! Atualização, desenho e mensagens independentes do backend.
//!
//! O [`Runtime`] conduz uma [`View`]: despacha entrada, ticks e mensagens de
//! tarefas, redesenha sob demanda e encerra de forma ordenada. Backends de
//! terminal e de janela dirigem o mesmo ciclo.
//!
//! - [`Request`] identifica um pedido em segundo plano, permite cancelá-lo e
//!   rejeita respostas antigas.
//! - [`process`] supervisiona processos externos com cancelamento e prazo.
//! - [`Clipboard`] e [`ClipboardBackend`] separam o pedido da aplicação do
//!   clipboard físico, que fica no adaptador.
//! - [`RasterLayer`] descreve imagens RGBA que backends com composição de
//!   pixels desenham sobre a interface, com [`Placement`] rolável, [`Fit`] e
//!   [`RasterLayer::project`]. [`PixelMetrics`] informa o tamanho da célula.
//! - `mermaid` (feature `mermaid`) renderiza diagramas com o `mmdc` do usuário.
//! - `desktop` (feature `desktop-notifications`) envia notificações nativas.

#[cfg(feature = "desktop-notifications")]
pub mod desktop;
#[cfg(feature = "mermaid")]
pub mod mermaid;
pub mod process;
mod raster;
pub use raster::{Fit, PixelMetrics, PixelRect, Placement, Projection, RasterLayer};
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
    /// Entrada normalizada vinda do backend.
    Input(rats_input::Event),
    /// Tick periódico, no intervalo configurado em [`Runtime::new`].
    Tick,
    /// Mensagem enviada por uma tarefa pela fila limitada.
    Message(M),
}

/// Operações de clipboard pedidas pela aplicação depois de processar a entrada.
///
/// O backend consulta o pedido com [`Runtime::take_clipboard_request`] e o
/// executa no clipboard físico, ou usa [`Runtime::service_clipboard`] com um
/// [`ClipboardBackend`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clipboard {
    /// Ler o clipboard. O conteúdo volta como [`rats_input::Event::Paste`].
    Read,
    /// Escrever o texto no clipboard.
    Write(String),
}

/// Clipboard físico de um backend.
///
/// Falhas são descritas em texto e chegam à aplicação como
/// [`rats_input::Event::ClipboardError`].
pub trait ClipboardBackend {
    /// Lê o texto atual do clipboard.
    fn read(&mut self) -> Result<String, String>;
    /// Substitui o conteúdo do clipboard.
    fn write(&mut self, text: &str) -> Result<(), String>;
}

/// Uma aplicação com uma interface Ratatui compartilhada.
pub trait View<M>: Application<Event = Event<M>> {
    /// Desenha o estado atual no quadro Ratatui.
    fn draw(&self, frame: &mut Frame<'_>);

    /// Camadas opcionais para backends que oferecem composição de pixels.
    fn raster_layers(&self) -> Vec<RasterLayer> {
        Vec::new()
    }

    /// Recebe o tamanho da célula em pixels quando o backend o conhece ou ele
    /// muda, por exemplo ao trocar de monitor. Backends de terminal não chamam.
    fn pixel_metrics_changed(&mut self, metrics: PixelMetrics) {
        let _ = metrics;
    }

    /// Pedido de clipboard pendente, consumido pelo backend após cada entrada.
    fn take_clipboard_request(&mut self) -> Option<Clipboard> {
        None
    }

    /// Permite que um diálogo de confirmação adie o encerramento solicitado pela janela.
    fn allow_window_close(&self) -> bool {
        true
    }

    /// Chamado uma única vez quando o runtime encerra. Cancele aqui processos e tarefas.
    fn shutdown(&mut self) {}
}

type Wake = Arc<dyn Fn() + Send + Sync>;
type WakeSlot = Arc<Mutex<Option<Wake>>>;

/// Remetente que acorda o backend depois de enfileirar uma mensagem.
pub struct NotifyingSender<M> {
    sender: SyncSender<M>,
    wake: WakeSlot,
}

// Manual para não exigir `M: Clone`, como faz `SyncSender`.
impl<M> Clone for NotifyingSender<M> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl<M> NotifyingSender<M> {
    /// Enfileira sem bloquear e acorda o backend se a mensagem entrou na fila.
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
    /// Marca o pedido como cancelado. Clones compartilham o mesmo estado.
    pub fn cancel(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }

    /// Indica se o pedido foi cancelado.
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
    metrics: Option<PixelMetrics>,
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
                metrics: None,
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

    /// Define como acordar o loop do backend quando uma mensagem chegar por
    /// [`NotifyingSender`]. Substitui o despertador anterior.
    pub fn set_waker(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        *self.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(wake));
    }

    /// Entrega um evento à aplicação e aplica o [`Update`] retornado.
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

    /// Pedido de clipboard pendente da aplicação; `None` depois do encerramento.
    pub fn take_clipboard_request(&mut self) -> Option<Clipboard> {
        if self.exiting {
            return None;
        }
        self.app.take_clipboard_request()
    }

    /// Executa o pedido de clipboard pendente no adaptador e devolve o resultado
    /// à aplicação como [`rats_input::Event::Paste`] ou
    /// [`rats_input::Event::ClipboardError`]. Retorna se havia pedido.
    pub fn service_clipboard(&mut self, clipboard: &mut impl ClipboardBackend) -> bool {
        let Some(request) = self.take_clipboard_request() else {
            return false;
        };
        let reply = match request {
            Clipboard::Read => clipboard
                .read()
                .map(|text| Some(rats_input::Event::Paste(text))),
            Clipboard::Write(text) => clipboard.write(&text).map(|()| None),
        };
        match reply {
            Ok(Some(event)) => self.dispatch(Event::Input(event)),
            Ok(None) => {}
            Err(error) => self.dispatch(Event::Input(rats_input::Event::ClipboardError(error))),
        }
        true
    }

    /// Camadas RGBA da aplicação para backends com composição de pixels.
    pub fn raster_layers(&self) -> Vec<RasterLayer> {
        self.app.raster_layers()
    }

    /// Registra as métricas de pixel do backend gráfico. Se mudaram, avisa a
    /// aplicação com [`View::pixel_metrics_changed`] e pede redesenho.
    pub fn set_pixel_metrics(&mut self, metrics: PixelMetrics) {
        if self.exiting || self.metrics == Some(metrics) {
            return;
        }
        self.metrics = Some(metrics);
        self.app.pixel_metrics_changed(metrics);
        self.dirty = true;
    }

    /// Últimas métricas de pixel informadas, ou `None` em backends de terminal.
    pub fn pixel_metrics(&self) -> Option<PixelMetrics> {
        self.metrics
    }

    /// Informa a aplicação do pedido de fechamento e aplica sua política.
    pub fn request_window_close(&mut self) {
        self.dispatch(Event::Input(rats_input::Event::Close));
        if !self.exiting && self.app.allow_window_close() {
            self.stop();
        }
    }

    /// Força o próximo desenho, por exemplo após redimensionar ou expor a janela.
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Processa até `capacity` mensagens da fila e emite o tick se o intervalo venceu.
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

    /// Desenha se a aplicação pediu redesenho.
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

    /// Indica se há redesenho pendente.
    pub fn needs_draw(&self) -> bool {
        self.dirty && !self.exiting
    }

    /// Indica se o runtime está encerrando.
    pub fn exiting(&self) -> bool {
        self.exiting
    }

    /// Encerra o ciclo e chama [`View::shutdown`] uma única vez.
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

    /// Aplicação que registra o que recebeu, para os testes do ciclo.
    #[derive(Default)]
    struct Probe {
        messages: Vec<u8>,
        inputs: Vec<rats_input::Event>,
        ticks: usize,
        draws: std::cell::Cell<usize>,
        shutdowns: usize,
        clipboard: Option<Clipboard>,
        metrics: Vec<PixelMetrics>,
    }
    impl Application for Probe {
        type Event = Event<u8>;
        fn info(&self) -> AppInfo {
            AppInfo {
                id: "probe",
                name: "Probe",
                version: "0",
            }
        }
        fn update(&mut self, event: Self::Event) -> Update {
            match event {
                Event::Message(0) => Update::Exit,
                Event::Message(n) => {
                    self.messages.push(n);
                    Update::Draw
                }
                Event::Tick => {
                    self.ticks += 1;
                    Update::Idle
                }
                Event::Input(input) => {
                    self.inputs.push(input);
                    Update::Draw
                }
            }
        }
    }
    impl View<u8> for Probe {
        fn draw(&self, _: &mut Frame<'_>) {
            self.draws.set(self.draws.get() + 1);
        }
        fn take_clipboard_request(&mut self) -> Option<Clipboard> {
            self.clipboard.take()
        }
        fn pixel_metrics_changed(&mut self, metrics: PixelMetrics) {
            self.metrics.push(metrics);
        }
        fn shutdown(&mut self) {
            self.shutdowns += 1;
        }
    }

    fn probe(capacity: usize) -> (Runtime<Probe, u8>, SyncSender<u8>) {
        Runtime::new(
            Probe::default(),
            Duration::from_secs(3600),
            NonZeroUsize::new(capacity).unwrap(),
        )
    }

    #[test]
    fn the_queue_is_bounded_and_drained_by_budget() {
        let (mut runtime, sender) = probe(2);
        sender.try_send(1).unwrap();
        sender.try_send(2).unwrap();
        assert!(matches!(sender.try_send(3), Err(TrySendError::Full(3))));
        runtime.advance(Instant::now());
        assert_eq!(runtime.app.messages, [1, 2]);
        sender.try_send(3).unwrap();
        sender.try_send(4).unwrap();
        runtime.advance(Instant::now());
        assert_eq!(runtime.app.messages, [1, 2, 3, 4]);
    }

    #[test]
    fn redraws_only_when_requested() {
        let (mut runtime, sender) = probe(4);
        let mut terminal = Terminal::new(TestBackend::new(2, 1)).unwrap();
        assert!(runtime.needs_draw());
        runtime.draw(&mut terminal).unwrap();
        runtime.draw(&mut terminal).unwrap();
        assert_eq!(runtime.app.draws.get(), 1);
        runtime.advance(Instant::now());
        runtime.draw(&mut terminal).unwrap();
        assert_eq!(runtime.app.draws.get(), 1);
        sender.try_send(5).unwrap();
        runtime.advance(Instant::now());
        assert!(runtime.needs_draw());
        runtime.draw(&mut terminal).unwrap();
        assert_eq!(runtime.app.draws.get(), 2);
        runtime.invalidate();
        let mut overlay = false;
        runtime
            .draw_with(&mut terminal, |_| overlay = true)
            .unwrap();
        assert!(overlay);
        assert_eq!(runtime.app.draws.get(), 3);
    }

    #[test]
    fn ticks_follow_the_interval() {
        let (mut runtime, _sender) = Runtime::new(
            Probe::default(),
            Duration::from_millis(10),
            NonZeroUsize::MIN,
        );
        let start = runtime.last_tick;
        runtime.advance(start + Duration::from_millis(5));
        assert_eq!(runtime.app.ticks, 0);
        runtime.advance(start + Duration::from_millis(10));
        assert_eq!(runtime.app.ticks, 1);
        runtime.advance(start + Duration::from_millis(15));
        assert_eq!(runtime.app.ticks, 1);
        assert!(runtime.wait_time() <= Duration::from_millis(16));
    }

    #[test]
    fn notifying_sender_wakes_the_backend() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (mut runtime, sender) = Runtime::new_notifying(
            Probe::default(),
            Duration::from_secs(3600),
            NonZeroUsize::MIN,
        );
        // Sem despertador, o envio ainda funciona.
        sender.try_send(1).unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = wakes.clone();
        runtime.set_waker(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        // Fila cheia: não acorda, porque nada entrou.
        assert!(sender.try_send(2).is_err());
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
        runtime.advance(Instant::now());
        let thread_sender = sender.clone();
        std::thread::spawn(move || thread_sender.try_send(3).unwrap())
            .join()
            .unwrap();
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        runtime.advance(Instant::now());
        assert_eq!(runtime.app.messages, [1, 3]);
    }

    #[test]
    fn notifying_sender_clones_without_clone_messages() {
        struct Opaque;
        fn clone_sender(sender: &NotifyingSender<Opaque>) -> NotifyingSender<Opaque> {
            sender.clone()
        }
        let (sender, _) = mpsc::sync_channel(1);
        let original = NotifyingSender {
            sender,
            wake: WakeSlot::default(),
        };
        let _ = clone_sender(&original);
    }

    #[test]
    fn exit_stops_dispatch_and_shuts_down_once() {
        let (mut runtime, sender) = probe(4);
        sender.try_send(0).unwrap();
        sender.try_send(7).unwrap();
        runtime.advance(Instant::now());
        assert!(runtime.exiting());
        assert!(!runtime.needs_draw());
        assert!(runtime.app.messages.is_empty());
        runtime.app.clipboard = Some(Clipboard::Read);
        assert_eq!(runtime.take_clipboard_request(), None);
        runtime.stop();
        runtime.request_window_close();
        assert_eq!(runtime.app.shutdowns, 1);
    }

    #[test]
    fn window_close_reaches_the_view_before_stopping() {
        let (mut runtime, _sender) = probe(1);
        runtime.request_window_close();
        assert_eq!(runtime.app.inputs, [rats_input::Event::Close]);
        assert!(runtime.exiting());
        assert_eq!(runtime.app.shutdowns, 1);
    }

    /// Clipboard simulado, sem acesso ao clipboard do sistema.
    #[derive(Default)]
    struct FakeClipboard {
        text: String,
        fail: bool,
    }
    impl ClipboardBackend for FakeClipboard {
        fn read(&mut self) -> Result<String, String> {
            if self.fail {
                return Err("indisponível".into());
            }
            Ok(self.text.clone())
        }
        fn write(&mut self, text: &str) -> Result<(), String> {
            if self.fail {
                return Err("somente leitura".into());
            }
            self.text = text.to_owned();
            Ok(())
        }
    }

    #[test]
    fn clipboard_requests_go_through_the_adapter() {
        let (mut runtime, _sender) = probe(1);
        let mut clipboard = FakeClipboard::default();
        assert!(!runtime.service_clipboard(&mut clipboard));

        runtime.app.clipboard = Some(Clipboard::Write("rats".into()));
        assert!(runtime.service_clipboard(&mut clipboard));
        assert_eq!(clipboard.text, "rats");
        assert!(runtime.app.inputs.is_empty());

        runtime.app.clipboard = Some(Clipboard::Read);
        assert!(runtime.service_clipboard(&mut clipboard));
        assert_eq!(
            runtime.app.inputs,
            [rats_input::Event::Paste("rats".into())]
        );

        clipboard.fail = true;
        runtime.app.clipboard = Some(Clipboard::Read);
        runtime.service_clipboard(&mut clipboard);
        runtime.app.clipboard = Some(Clipboard::Write("x".into()));
        runtime.service_clipboard(&mut clipboard);
        assert_eq!(
            runtime.app.inputs[1..],
            [
                rats_input::Event::ClipboardError("indisponível".into()),
                rats_input::Event::ClipboardError("somente leitura".into()),
            ]
        );
        assert_eq!(clipboard.text, "rats");
    }

    #[test]
    fn pixel_metrics_reach_the_view_only_when_they_change() {
        let (mut runtime, _sender) = probe(1);
        assert_eq!(runtime.pixel_metrics(), None);
        let metrics = PixelMetrics {
            cell_width: 8,
            cell_height: 16,
            scale_factor: 1.0,
        };
        let mut terminal = Terminal::new(TestBackend::new(2, 1)).unwrap();
        runtime.draw(&mut terminal).unwrap();
        runtime.set_pixel_metrics(metrics);
        assert!(runtime.needs_draw());
        runtime.draw(&mut terminal).unwrap();
        runtime.set_pixel_metrics(metrics);
        assert!(!runtime.needs_draw());
        let hidpi = PixelMetrics {
            cell_width: 16,
            cell_height: 32,
            scale_factor: 2.0,
        };
        runtime.set_pixel_metrics(hidpi);
        assert_eq!(runtime.app.metrics, [metrics, hidpi]);
        assert_eq!(runtime.pixel_metrics(), Some(hidpi));
        runtime.stop();
        runtime.set_pixel_metrics(metrics);
        assert_eq!(runtime.app.metrics.len(), 2);
    }

    #[test]
    fn raster_layers_validate_their_buffers() {
        use ratatui::layout::Rect;
        let area = Rect::new(1, 1, 2, 2);
        let layer = RasterLayer::new(area, 2, 1, Arc::from(vec![0; 8])).unwrap();
        assert_eq!(layer.dimensions(), (2, 1));
        assert_eq!(layer.area, area);
        assert!(RasterLayer::new(area, 2, 1, Arc::from(vec![0; 7])).is_none());
        assert!(RasterLayer::new(area, 0, 1, Arc::from(Vec::new())).is_none());
        assert!(RasterLayer::new(Rect::default(), 1, 1, Arc::from(vec![0; 4])).is_none());
        assert!(RasterLayer::new(area, u32::MAX, u32::MAX, Arc::from(Vec::new())).is_none());
        let (runtime, _sender) = probe(1);
        assert!(runtime.raster_layers().is_empty());
    }
}
