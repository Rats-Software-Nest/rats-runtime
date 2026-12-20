# Integração

O runtime não depende de um backend. O host de terminal (rats-terminal) e o
consumidor gráfico (rats-wgpu) dirigem o mesmo `Runtime` e preservam as
assinaturas de `Runtime::new` e do desenho Ratatui (`draw`, `draw_with`).

| Responsabilidade | Onde fica |
|---|---|
| Ciclo, fila, ticks, redesenho, encerramento | rats-runtime |
| Supervisão de processos, cancelamento, prazo | rats-runtime (`process`) |
| Clipboard físico | adaptador do backend (`ClipboardBackend`) |
| Composição de pixels das `RasterLayer` | adaptador gráfico (rats-wgpu) |
| Políticas, logs e apresentação de diagnósticos | aplicação |

A divisão em `rats-runtime-core`, `-process`, `-task` e `-tui`, aprovada na
modularização v1, segue depois que estas APIs estabilizarem. A fachada
`rats-runtime` preserva o caminho dos consumidores.
