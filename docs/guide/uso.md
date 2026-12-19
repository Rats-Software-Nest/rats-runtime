# Uso

Inclua `rats-runtime` no manifesto do consumidor. No checkout integrado, mantenha
os crates rats lado a lado e siga as revisões registradas no seu projeto.
Use uma revisão publicada na `main` ao preparar uma versão estável.

Associe um `View` ao `Runtime`. `Request` cancela ou rejeita respostas atrasadas. `process::Processes` supervisiona filhos e permite aguardar encerramento. `desktop::notify` depende da feature `desktop-notifications`. Views podem oferecer operações de clipboard e camadas RGBA.
