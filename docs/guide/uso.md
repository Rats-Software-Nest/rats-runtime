# Uso

Inclua `rats-runtime` no manifesto do consumidor por Git, fixado em tag de
release ou em `rev` da `main`. Todos os crates de uma aplicação devem usar a
mesma referência de `rats-runtime`, `rats-core` e `rats-input`; caso contrário
o Cargo trata as cópias como crates diferentes.

```toml
[dependencies]
rats-runtime = { git = "https://github.com/Rats-Software-Nest/rats-runtime", tag = "vX.Y.Z", features = ["mermaid"] }
```

## Ciclo

1. Implemente `View<M>` para a aplicação. `M` é o tipo das mensagens das tarefas.
2. Crie o runtime com `Runtime::new(app, tick, capacidade)`. O remetente
   devolvido escreve numa fila limitada; tarefas usam `try_send` para não bloquear.
   Backends gráficos usam `Runtime::new_notifying` e `set_waker` para acordar
   o loop quando chega uma mensagem.
3. A cada volta do loop o backend chama `dispatch` para a entrada, `advance`
   para mensagens e ticks, `service_clipboard` (ou `take_clipboard_request`) e
   `draw`/`draw_with` quando `needs_draw()` for verdadeiro.
4. `request_window_close` entrega `Close` à aplicação e respeita
   `View::allow_window_close`. `stop` chama `View::shutdown` uma única vez.

## Pedidos em segundo plano

`Request` identifica um pedido. Guarde o pedido atual no estado da aplicação e,
quando a resposta chegar, use `atual.accepts(&resposta)`: respostas de pedidos
antigos ou cancelados são rejeitadas, então nunca substituem o resultado atual.

```rust
let request = processes.start(command, Some(timeout), move |request, exit| {
    let _ = sender.try_send(Msg::Finished(request, exit));
})?;
self.current = request;
// em update:
Event::Message(Msg::Finished(request, exit)) if self.current.accepts(&request) => { /* ... */ }
```

## Clipboard

A aplicação devolve `Clipboard::Read` ou `Clipboard::Write` em
`View::take_clipboard_request`. O clipboard físico fica no adaptador do
backend, que implementa `ClipboardBackend`; `Runtime::service_clipboard`
executa o pedido e devolve `Paste` ou `ClipboardError` à aplicação.

## Camadas RGBA

`View::raster_layers` devolve `RasterLayer`s em coordenadas de células.
Backends com composição de pixels (rats-wgpu) desenham as camadas sobre a
interface; backends de terminal podem ignorá-las.
