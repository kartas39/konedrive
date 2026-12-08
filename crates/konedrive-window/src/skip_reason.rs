//! Why an item OneDrive has cannot be shown in the folder (`Folder.Skipped`'s reasons, and the
//! detail of a `name-taken-in-onedrive` event), in words.

/// The sentence of a reason as sent: the catalogue's, which konedrivectl says too.
pub use konedrive_text::skipped::text;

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
