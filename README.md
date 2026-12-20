# rats-runtime

Despacho de entrada, redesenho sob demanda, ticks, fila limitada de mensagens e encerramento. Produtores de tarefas podem usar `try_send`. O runtime funciona com qualquer `Backend` do Ratatui.

## APIs

- `Request`: cancela pedidos e rejeita respostas antigas.
- `process`: supervisão de processos com cancelamento, prazo e limpeza do grupo.
- `Clipboard` e `ClipboardBackend`: o clipboard físico fica no adaptador.
- `RasterLayer`: imagens RGBA para backends com composição de pixels.
- `mermaid` (feature opcional): diagramas com o `mmdc` instalado pelo usuário.
- `desktop` (feature opcional `desktop-notifications`): notificações nativas.

A documentação completa fica em `docs/` (Sphinx + MyST) e no Rustdoc.

## Desenvolvimento

Requer Rust 1.92 ou posterior. As dependências rats vêm do GitHub por `git`, fixadas em tag de release ou em `rev` da `main`, então o crate compila isolado e também como dependência Git de outros projetos. Todos os consumidores devem usar a mesma referência para cada biblioteca, senão o Cargo trata as cópias como crates diferentes. Este crate usa `rats-core`, `rats-input`.

```sh
cargo test --locked
cargo doc --locked --no-deps
```

Para validar contra um checkout local de uma irmã, use um patch temporário, sem commitá-lo:

```sh
cargo test --config 'patch."https://github.com/Rats-Software-Nest/rats-core".rats-core.path="../rats-core"'
```
