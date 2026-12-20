# Mudanças

## Em desenvolvimento

- `Request` cancela pedidos e rejeita respostas antigas.
- `process::{supervise, Processes, ProcessExit}`: supervisão com cancelamento,
  prazo e limpeza do grupo de processos, inclusive ao fim normal no Linux e no macOS.
- `Clipboard`, `ClipboardBackend` e `Runtime::service_clipboard`.
- `RasterLayer` e `View::raster_layers`; `View::allow_window_close`,
  `View::shutdown`, `Runtime::request_window_close`, `new_notifying`,
  `set_waker` e `draw_with` para o rats-wgpu.
- Feature opcional `mermaid`: `mermaid::render` e `mermaid::png_layer`.
- Feature opcional `desktop-notifications`: `desktop::notify`.
- Dependências rats por Git: rats-core `94bf765`, rats-input `v0.1.1`.

[Histórico anterior no repositório](https://github.com/Rats-Software-Nest/rats-runtime/blob/main/CHANGELOG.md).
