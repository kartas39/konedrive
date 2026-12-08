//! Opening what is outside the window: a web page or a folder in the program the desktop
//! chooses (the OpenURI portal, else `xdg-open`), and files shown selected in the file manager
//! (`org.freedesktop.FileManager1`, else their folder opened).

use std::path::Path;

/// A local path as a `file://` URI.
pub fn file_uri(path: &str) -> Option<String> {
    url::Url::from_file_path(Path::new(path)).ok().map(String::from)
}

/// Opens `uri` (a web page, or a `file://` one) as the desktop does; `token` lets the program
/// that opens it take the focus.
pub async fn open_uri(uri: &str, token: Option<&str>) -> Result<(), String> {
    let portal = async {
        let parsed = ashpd::Uri::parse(uri).map_err(|error| error.to_string())?;
        let mut request = ashpd::desktop::open_uri::OpenFileRequest::default().ask(false);
        if let Some(token) = token {
            request = request.activation_token(ashpd::ActivationToken::from(token.to_owned()));
        }
        request.send_uri(&parsed).await.map_err(|error| error.to_string())?;
        Ok::<(), String>(())
    };
    if portal.await.is_ok() {
        return Ok(());
    }
    // No portal: the desktop's own opener.
    let mut command = tokio::process::Command::new("xdg-open");
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    let status = command.arg(uri).status().await.map_err(|error| format!("xdg-open: {error}"))?;
    if status.success() { Ok(()) } else { Err(format!("xdg-open {uri}: {status}")) }
}

/// Opens the folder at `path`.
pub async fn open_folder(path: &str, token: Option<&str>) -> Result<(), String> {
    let uri = file_uri(path).ok_or_else(|| format!("not a full path: {path}"))?;
    open_uri(&uri, token).await
}

/// Shows `paths` in the file manager, selected; with no file manager that can, the folder of
/// the first is opened. `token` lets the file manager take the focus.
pub async fn show_items(connection: &zbus::Connection, paths: &[String], token: Option<&str>) -> Result<(), String> {
    let uris: Vec<String> = paths.iter().filter_map(|path| file_uri(path)).collect();
    let shown = connection
        .call_method(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            Some("org.freedesktop.FileManager1"),
            "ShowItems",
            &(uris, token.unwrap_or_default()),
        )
        .await;
    if shown.is_ok() {
        return Ok(());
    }
    let Some(first) = paths.first() else { return Ok(()) };
    open_folder(crate::folder_text::parent(first), token).await
}

#[cfg(test)]
mod tests;
