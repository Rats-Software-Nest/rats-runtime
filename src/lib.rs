//! Atualização, desenho e mensagens independentes do backend.

#[cfg(feature = "desktop-notifications")]
pub mod desktop;

use ratatui::{Frame, Terminal, backend::Backend};
use rats_core::{Application, Update};
use std::{
    num::NonZeroUsize,
    sync::mpsc::{self, Receiver, SyncSender},
    time::{Duration, Instant},
};

/// Eventos entregues à aplicação pelo runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event<M> {
    Input(rats_input::Event),
    Tick,
    Message(M),
}

/// Uma aplicação com uma interface Ratatui compartilhada.
pub trait View<M>: Application<Event = Event<M>> {
    fn draw(&self, frame: &mut Frame<'_>);

    fn shutdown(&mut self) {}
}

/// Estado do ciclo, dirigido pelo terminal ou pelo loop gráfico.
pub struct Runtime<A: View<M>, M> {
    app: A,
    messages: Receiver<M>,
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
                budget: capacity,
                tick_interval: tick_interval.max(Duration::from_millis(1)),
                last_tick: Instant::now(),
                dirty: true,
                exiting: false,
            },
            sender,
        )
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
        if self.dirty && !self.exiting {
            terminal.draw(|frame| self.app.draw(frame))?;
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
                Event::Input(rats_input::Event::Close) => Update::Exit,
                _ => Update::Idle,
            }
        }
    }
    impl View<u8> for App {
        fn draw(&self, frame: &mut Frame<'_>) {
            frame.render_widget(Paragraph::new(self.0.to_string()), frame.area());
        }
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
