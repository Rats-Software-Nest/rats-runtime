# Features Cargo

| Feature | Padrão | Dependências | Uso |
|---|---|---|---|
| `mermaid` | não | `image` (PNG), `tempfile` | Renderiza diagramas com o `mmdc` instalado pelo usuário. Habilitada no build padrão com janela do rats-chatgpt. |
| `desktop-notifications` | não | `notify-rust` | `desktop::notify(app, título, corpo, ícone)` com o serviço do sistema. Valida a configuração opcional `notificacoes` do rats-chatgpt. |

O build sem features (`--no-default-features`) contém o ciclo, `Request`,
`process`, clipboard e camadas, sem dependências além de `ratatui`, `rats-core`,
`rats-input` e, no Unix, `libc`.

## Notificações desktop

`desktop::notify` usa o serviço de notificações do D-Bus da sessão no Linux e
os serviços nativos do macOS e do Windows. A chamada pode bloquear: execute-a
numa tarefa de fundo, fora do laço de eventos e do desenho, e trate o `Result`.
Em outros sistemas retorna um erro com `std::io::ErrorKind::Unsupported`.

O teste com notificação real é ignorado por padrão; rode
`cargo test --features desktop-notifications -- --ignored` numa sessão Linux
com D-Bus e servidor de notificações.

## Mermaid

`mermaid::render(mmdc, fonte, request, prazo, callback)` executa o `mmdc`
escolhido pela aplicação sob supervisão, com `securityLevel` estrito, num
diretório temporário. O callback recebe os bytes PNG ou um `io::Error` com
diagnóstico:

| Situação | `ErrorKind` |
|---|---|
| `mmdc` ausente | `NotFound`, com instrução de instalação |
| Saída que não é PNG ou maior que 32 MiB | `InvalidData` |
| `mmdc` terminou com erro | `Other`, com até 4 KiB do stderr |
| Prazo excedido | `TimedOut` |
| Pedido cancelado | `Interrupted` |

Em qualquer erro a aplicação continua mostrando o código Mermaid como texto.
`mermaid::png_layer` decodifica o PNG para uma `RasterLayer`, limitando o
arquivo a 32 MiB, as dimensões a 4096 px e a alocação a 128 MiB.
