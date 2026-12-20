# Referência Rust

<a href="../rustdoc/rats_runtime/index.html">Abrir Rustdoc</a>.

| Item | Descrição |
|---|---|
| `Runtime` | Ciclo de despacho, fila limitada, ticks, desenho e encerramento |
| `View` | Contrato da aplicação: desenho, camadas, clipboard, fechamento e `shutdown` |
| `Event` | Entrada, tick ou mensagem |
| `NotifyingSender` | Remetente que acorda o backend |
| `Request` | Identidade e cancelamento de pedidos; rejeita respostas antigas |
| `Clipboard`, `ClipboardBackend` | Pedido da aplicação e adaptador físico |
| `RasterLayer` | Imagem RGBA em coordenadas de células |
| `process::{supervise, Processes, ProcessExit}` | Supervisão de processos |
| `mermaid::{render, png_layer}` | Feature `mermaid` |
| `desktop::notify` | Feature `desktop-notifications` |
