//! The folder an account has, recorded once more in its own directory
//! (`accounts/<id>/folder.toml`) as `config.toml` records it: what the start's clean-up gives
//! back once the account is gone from `config.toml` (`docs/design/accounts.md` §4.4).
//! `config.toml` stays the folder's record for everything else.

use std::path::Path;

use super::RootConfig;

/// Records `root` in `file`, or removes the file for no folder; nothing is written where the
/// file says so already. A failure is logged: the account and its folder do not depend on it.
pub(crate) fn write(file: &Path, root: Option<&RootConfig>) {
    if read(file).as_ref() == root {
        return;
    }
    let written = match root {
        Some(root) => toml::to_string(root).map_err(anyhow::Error::from).and_then(|text| super::atomic::write_atomic(file, text.as_bytes())),
        None => match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        },
    };
    if let Err(e) = written {
        tracing::warn!("cannot record the account's folder in {}: {e}", file.display());
    }
}

/// The folder `file` records; none where there is no file, or none that can be read as one.
pub(crate) fn read(file: &Path) -> Option<RootConfig> {
    toml::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

#[cfg(test)]
mod tests;
