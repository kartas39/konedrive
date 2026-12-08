//! Why an item OneDrive has cannot be shown in the folder (`Folder.Skipped`'s reasons, and the
//! detail of a `name-taken-in-onedrive` event), in words.

/// The sentence of a reason as stored.
pub fn text(reason: &str) -> &'static str {
    match reason {
        "name-too-long" => "The name is longer than Linux allows (255 bytes; a Cyrillic letter takes two).",
        "personal-vault" => "The Personal Vault is locked separately and is not synced.",
        "shared" => "A shared folder added to your OneDrive; shared folders are not synced yet.",
        "onenote" => "A OneNote notebook, which is not a file.",
        "reserved-name" => "The name begins with .konedrive-, which konedrive keeps for itself.",
        _ => "It is neither a file nor a folder konedrive can show.",
    }
}

/// What Issues says of one item: why it is not shown, then, for one still on this computer,
/// what keeps it and where it is.
pub fn why(item: &konedrive_dbus::rows::NotInFolder) -> String {
    let mut why = text(&item.reason).to_owned();
    if let Some(still_here) = konedrive_text::waits::text(&item.waits) {
        why.push(' ');
        why.push_str(&still_here);
    }
    if !item.here.is_empty() {
        why.push_str(&format!(" It is at {}.", item.here));
    }
    why
}

#[cfg(test)]
mod tests;
