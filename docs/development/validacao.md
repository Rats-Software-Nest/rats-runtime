# Contribuição e validação

Envie mudanças por PR para `develop`. O CI roda formatação, e para cada
combinação de features (padrão, `--no-default-features`, `--features mermaid`,
`--features desktop-notifications` e `--all-features`) build, Clippy e testes com o lockfile, em Linux, macOS e
Windows. O job `docs` valida Rustdoc e Sphinx sem avisos.

```sh
cargo fmt --check
for f in "" --no-default-features "--features mermaid" "--features desktop-notifications" --all-features; do
  cargo clippy --locked --all-targets --jobs 5 $f -- -D warnings
  cargo test --locked --jobs 5 $f
done
RUSTDOCFLAGS="-D warnings" cargo doc --locked --all-features --no-deps --jobs 5
python -m pip install -r docs/requirements.txt
sphinx-build -W --keep-going -n -b html docs docs/_build/html
```

## Testes

Os testes cobrem fila limitada, redesenho, ticks, despertar, fechamento,
encerramento único, clipboard com adaptador simulado, validação de camadas,
cancelamento, prazo, falha de spawn, limpeza de descendentes, respostas antigas
e Mermaid com executáveis falsos (PNG válido, saída inválida, falha com stderr,
ausência, cancelamento e prazo). Os testes de processos e do `mmdc` falso rodam
no Unix.

Para validar contra um checkout local de uma biblioteca irmã, use um patch
temporário sem commitá-lo, como descrito no README.

## Licença

`publish = false`. A licença decidida para bibliotecas (MIT OR Apache-2.0) ainda
não foi aplicada ao repositório.
