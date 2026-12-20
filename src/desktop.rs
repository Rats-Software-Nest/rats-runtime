//! Notificações nativas para aplicações desktop.

/// Envia uma notificação pelo serviço do sistema.
///
/// Execute em uma tarefa de fundo, fora do laço de eventos e do desenho. A chamada
/// pode bloquear enquanto o serviço responde.
///
/// Em Linux, `app` identifica a aplicação e `icon` pode indicar um ícone do tema.
/// Em macOS e Windows, a identidade e o ícone são definidos pelo sistema.
///
/// # Erros
///
/// Propaga erros de comunicação com o serviço de notificações. Em outros sistemas
/// operacionais, retorna um erro de E/S com [`std::io::ErrorKind::Unsupported`].
pub fn notify(
    app: &str,
    title: &str,
    body: &str,
    icon: Option<&str>,
) -> Result<(), rats_core::Error> {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    {
        notify_rust::Notification::new()
            .appname(app)
            .summary(title)
            .body(body)
            .icon(icon.unwrap_or_default())
            .show()?;
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, title, body, icon);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "notificações desktop indisponíveis",
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    /// Envia uma notificação real. Requer uma sessão com serviço de
    /// notificações; rode com `cargo test --features desktop-notifications -- --ignored`.
    #[test]
    #[ignore = "requer serviço de notificações da sessão"]
    fn sends_a_real_notification() {
        super::notify("rats-runtime", "rats-runtime", "Teste de notificação", None).unwrap();
    }
}
