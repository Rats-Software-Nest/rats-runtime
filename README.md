# rats-runtime

Despacho de entrada, redesenho sob demanda, ticks, fila limitada de mensagens e encerramento. Produtores de tarefas podem usar `try_send`. O runtime funciona com qualquer `Backend` do Ratatui.

## Notificações desktop

Habilite a feature Cargo `desktop-notifications`, desativada por padrão, para usar `rats_runtime::desktop::notify(app, title, body, icon)`. Em Linux, a função usa o serviço de notificações do D-Bus da sessão. Também usa os serviços nativos de macOS e Windows.

A chamada pode bloquear. Execute-a em uma tarefa de fundo, fora do laço de eventos e do desenho. Trate o `Result` para receber falhas do serviço. Em outros sistemas operacionais, a função retorna um erro com `std::io::ErrorKind::Unsupported`.

## Desenvolvimento

Requer Rust 1.92 ou posterior. Em um checkout integrado, mantenha os repositórios irmãos no mesmo diretório. Este crate usa `rats-core`, `rats-input`.

```sh
cargo test --locked
cargo doc --locked --no-deps
```
