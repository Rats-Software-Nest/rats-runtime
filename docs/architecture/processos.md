# Processos e cancelamento

`process::supervise` cria uma thread `rats-process` por comando. A thread faz o
spawn, acompanha o filho a cada 15 ms e chama o callback uma única vez com
`ProcessExit::Exited`, `Cancelled`, `TimedOut` ou o erro de spawn.

- No Unix o filho lidera um grupo de processos próprio. Cancelamento e prazo
  enviam `SIGKILL` ao grupo inteiro e recolhem o filho.
- No Linux e no macOS, ao fim normal, os descendentes que ainda estiverem no
  grupo também são encerrados, para que nenhum subprocesso sobreviva ao pedido.
  Isso é feito antes de recolher o líder (`waitid` com `WNOWAIT`), então o grupo
  não pode ter sido reaproveitado. Em outros Unix essa limpeza não é feita, para
  não arriscar um grupo reaproveitado. Processos que saem do grupo (`setsid`)
  não são alcançados.
- Como o grupo roda em segundo plano, configure `stdin` com `Stdio::null()` ou
  um arquivo: um processo que lê o terminal recebe `SIGTTIN` e fica parado até o
  cancelamento ou o prazo.
- Em outras plataformas apenas o filho direto é encerrado.
- Um pedido cancelado antes do spawn nunca inicia o processo.

`process::Processes` guarda os pedidos de uma aplicação: `start` devolve o
`Request`, `reap` recolhe as threads terminadas e `shutdown` cancela tudo e
espera as threads e os callbacks. `Drop` chama `shutdown`. Os callbacks devem
enviar resultados sem bloquear.

Como o runtime não drena pipes, configure `stdout`/`stderr` com arquivos ou
`Stdio::null()`.

## Logs

O runtime não grava logs: os erros chegam como `io::Result` no callback, e a
aplicação decide o destino conforme as especificações rats e o rats-logging.
