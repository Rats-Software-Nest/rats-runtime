# rats-runtime

Despacho de entrada, redesenho sob demanda, ticks, fila limitada de mensagens e encerramento. Produtores de tarefas podem usar `try_send`. O runtime funciona com qualquer `Backend` do Ratatui.

## Desenvolvimento

Requer Rust 1.92 ou posterior. Em um checkout integrado, mantenha os repositórios irmãos no mesmo diretório. Este crate usa `rats-core`, `rats-input`.

```sh
cargo test --locked
cargo doc --locked --no-deps
```
