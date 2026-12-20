# Histórico

## Não lançado

- Camada raster: `Placement` (posição em células, aceita negativos para rolagem), `Fit` (`Fill`, `Contain`, `Cover`), `RasterLayer::{with_placement, with_fit, project, shares_pixels, same_layout}`, `Projection`, `PixelRect`, `PixelMetrics`, `Runtime::{set_pixel_metrics, pixel_metrics}` e `View::pixel_metrics_changed`. Acréscimos sem quebra: `RasterLayer::new` mantém o comportamento (esticar sobre `area`).
- Etapa 2A: `Request`, `process::{supervise, Processes, ProcessExit}` com cancelamento, prazo e limpeza do grupo de processos; `Clipboard`, `ClipboardBackend` e `Runtime::service_clipboard`; `RasterLayer`; métodos padrão de `View` (`raster_layers`, `take_clipboard_request`, `allow_window_close`, `shutdown`); `Runtime::new_notifying`, `set_waker`, `request_window_close` e `draw_with`. As assinaturas de `Runtime::new` e `draw` não mudam.
- Feature opcional `mermaid` (`mermaid::render`, `mermaid::png_layer`) com o `mmdc` instalado pelo usuário.
- Feature opcional `desktop-notifications` (`desktop::notify`), desativada por padrão.
- Documentação Sphinx + MyST em `docs/` e CI com as combinações de features.
- Dependências rats (rats-core, rats-input) trocadas de `path = "../…"` por `git` com tag ou `rev` fixo, para o crate resolver como dependência Git. O CI deixa de clonar as irmãs lado a lado.

## 0.1.0

Despacho de entrada, redesenho sob demanda, ticks, fila limitada de mensagens e encerramento. Produtores de tarefas podem usar `try_send`. O runtime funciona com qualquer `Backend` do Ratatui.
