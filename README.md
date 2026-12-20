# rats-runtime

Despacho de entrada, redesenho sob demanda, ticks, fila limitada de mensagens e encerramento. Produtores de tarefas podem usar `try_send`. O runtime funciona com qualquer `Backend` do Ratatui.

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
