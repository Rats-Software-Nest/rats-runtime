//! Renderização opcional de Mermaid com o executável mmdc instalado pelo usuário.
//!
//! Disponível com a feature `mermaid`. O runtime não instala nem procura o
//! renderizador: a aplicação escolhe o caminho de um `mmdc` confiável. Toda
//! falha chega ao callback como [`io::Error`] com uma mensagem de diagnóstico;
//! a aplicação deve continuar mostrando o código Mermaid como texto.
//!
//! - Falta do executável: [`io::ErrorKind::NotFound`].
//! - Saída que não é PNG, ou maior que 32 MiB: [`io::ErrorKind::InvalidData`].
//! - Término com erro: [`io::ErrorKind::Other`], com o fim do stderr do `mmdc`.
//! - Prazo: [`io::ErrorKind::TimedOut`]. Cancelamento: [`io::ErrorKind::Interrupted`].

use crate::{
    Request,
    process::{ProcessExit, supervise},
};
use std::{
    fs,
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    thread::JoinHandle,
    time::Duration,
};

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAX_PNG: u64 = 32 * 1024 * 1024;
const MAX_DIAGNOSTIC: u64 = 4 * 1024;
/// Maior largura ou altura aceita por [`png_layer`], em pixels.
pub const MAX_DIMENSION: u32 = 4096;

/// Renderiza Mermaid para PNG fora do ciclo da interface.
///
/// O chamador escolhe um executável `mmdc` confiável. O processo roda sob
/// [`supervise`], com `securityLevel` estrito, em um diretório temporário
/// removido ao fim. Erros, prazo e cancelamento chegam ao callback; o retorno
/// só falha se não for possível preparar os arquivos ou criar a thread.
pub fn render(
    mmdc: &Path,
    source: &str,
    request: Request,
    timeout: Duration,
    on_exit: impl FnOnce(io::Result<Vec<u8>>) + Send + 'static,
) -> io::Result<JoinHandle<()>> {
    let work = tempfile::tempdir()?;
    let input = work.path().join("diagram.mmd");
    let output = work.path().join("diagram.png");
    let config = work.path().join("config.json");
    let diagnostics = work.path().join("stderr.txt");
    fs::write(&input, source)?;
    fs::write(&config, r#"{"securityLevel":"strict"}"#)?;
    let stderr = fs::File::create(&diagnostics)?;

    let mut command = Command::new(mmdc);
    command
        .arg("-i")
        .arg(input)
        .arg("-o")
        .arg(&output)
        .arg("-c")
        .arg(config)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr);

    let executable = mmdc.to_path_buf();
    supervise(command, request, Some(timeout), move |result| {
        let _workspace = work;
        let result = result.map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "renderizador Mermaid não encontrado em {}; instale o mmdc (@mermaid-js/mermaid-cli)",
                        executable.display()
                    ),
                )
            } else {
                error
            }
        });
        on_exit(result.and_then(|exit| match exit {
            ProcessExit::Exited(status) if status.success() => read_png(&output),
            ProcessExit::Exited(status) => {
                let detail = read_diagnostic(&diagnostics);
                Err(io::Error::other(if detail.is_empty() {
                    format!("mmdc terminou com {status}")
                } else {
                    format!("mmdc terminou com {status}: {detail}")
                }))
            }
            ProcessExit::TimedOut => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "mmdc excedeu o prazo",
            )),
            ProcessExit::Cancelled => Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "diagrama cancelado",
            )),
        }));
    })
}

/// Decodifica um PNG para uma [`crate::RasterLayer`], limitando o arquivo a
/// 32 MiB, as dimensões a [`MAX_DIMENSION`] e a alocação a 128 MiB.
pub fn png_layer(asset: &[u8], area: ratatui::layout::Rect) -> io::Result<crate::RasterLayer> {
    if asset.len() as u64 > MAX_PNG {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PNG excede o limite",
        ));
    }
    let mut reader =
        image::ImageReader::with_format(io::Cursor::new(asset), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader.decode().map_err(io::Error::other)?.into_rgba8();
    let (width, height) = pixels.dimensions();
    crate::RasterLayer::new(area, width, height, pixels.into_raw().into())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "área de imagem inválida"))
}

/// Lê o fim do stderr do mmdc, limitado, para compor o diagnóstico.
fn read_diagnostic(path: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(file) = fs::File::open(path) {
        let _ = file.take(MAX_DIAGNOSTIC).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

fn read_png(path: &Path) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    fs::File::open(path)?
        .take(MAX_PNG + 1)
        .read_to_end(&mut result)?;
    if result.len() as u64 > MAX_PNG || !result.starts_with(PNG_SIGNATURE) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "mmdc não produziu um PNG utilizável",
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([0x28, 0x21, 0x1c, 0xff]))
            .write_to(&mut io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn run(mmdc: &Path, request: Request, timeout: Duration) -> io::Result<Vec<u8>> {
        let (tx, rx) = mpsc::channel();
        let handle = render(mmdc, "graph LR; A-->B", request, timeout, move |result| {
            tx.send(result).unwrap()
        })
        .unwrap();
        handle.join().unwrap();
        rx.recv().unwrap()
    }

    #[test]
    fn missing_renderer_produces_a_diagnostic() {
        let error = run(
            Path::new("/nonexistent/rats/mmdc"),
            Request::default(),
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(error.to_string().contains("mmdc"), "{error}");
    }

    #[test]
    fn decodes_png_into_a_layer() {
        let area = ratatui::layout::Rect::new(0, 0, 4, 2);
        let layer = png_layer(&png(3, 2), area).unwrap();
        assert_eq!(layer.dimensions(), (3, 2));
        assert_eq!(layer.rgba().len(), 3 * 2 * 4);
        assert_eq!(&layer.rgba()[..4], &[0x28, 0x21, 0x1c, 0xff]);
    }

    #[test]
    fn rejects_oversized_or_invalid_png() {
        let area = ratatui::layout::Rect::new(0, 0, 4, 2);
        assert!(png_layer(&png(MAX_DIMENSION + 1, 1), area).is_err());
        assert!(png_layer(b"not a png", area).is_err());
        assert!(png_layer(&png(1, 1), ratatui::layout::Rect::default()).is_err());
    }

    #[cfg(unix)]
    fn fake_mmdc(folder: &Path, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let executable = folder.join("mmdc");
        fs::write(&executable, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        executable
    }

    #[cfg(unix)]
    #[test]
    fn uses_the_requested_executable_and_returns_png() {
        let tmp = tempfile::tempdir().unwrap();
        let fixture = tmp.path().join("fixture.png");
        fs::write(&fixture, png(2, 2)).unwrap();
        // Argumentos: -i entrada -o saída -c config.
        let executable = fake_mmdc(
            tmp.path(),
            &format!(
                "[ \"$1\" = -i ] && [ \"$3\" = -o ] && [ \"$5\" = -c ] || exit 9\n\
                 grep -q strict \"$6\" || exit 8\n\
                 cp '{}' \"$4\"",
                fixture.display()
            ),
        );
        let output = run(&executable, Request::default(), Duration::from_secs(2)).unwrap();
        let layer = png_layer(&output, ratatui::layout::Rect::new(0, 0, 1, 1)).unwrap();
        assert_eq!(layer.dimensions(), (2, 2));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_output_that_is_not_png() {
        let tmp = tempfile::tempdir().unwrap();
        let executable = fake_mmdc(tmp.path(), "printf '<svg/>' > \"$4\"");
        let error = run(&executable, Request::default(), Duration::from_secs(2)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[cfg(unix)]
    #[test]
    fn reports_failures_with_stderr() {
        let tmp = tempfile::tempdir().unwrap();
        let executable = fake_mmdc(tmp.path(), "echo 'Parse error on line 1' >&2; exit 1");
        let error = run(&executable, Request::default(), Duration::from_secs(2)).unwrap_err();
        assert!(
            error.to_string().contains("Parse error on line 1"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn cancellation_and_timeout_stop_the_renderer() {
        let tmp = tempfile::tempdir().unwrap();
        let executable = fake_mmdc(tmp.path(), "sleep 5");
        let request = Request::default();
        let cancel = request.clone();
        let (tx, rx) = mpsc::channel();
        let started = std::time::Instant::now();
        let handle = render(
            &executable,
            "graph LR; A-->B",
            request,
            Duration::from_secs(5),
            move |result| tx.send(result).unwrap(),
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        cancel.cancel();
        handle.join().unwrap();
        let error = rx.recv().unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
        assert!(started.elapsed() < Duration::from_secs(2));

        let error = run(&executable, Request::default(), Duration::from_millis(50)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    }
}
