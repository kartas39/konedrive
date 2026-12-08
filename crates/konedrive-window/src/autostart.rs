//! Start at login: an XDG autostart entry for KOneDrive in the config folder, which starts it
//! in the tray ([`Autostart`]). The choice is kept in konedriverc too, so that the first run
//! turns it on once and never again.

use std::path::PathBuf;

use crate::konedriverc::{self, Konedriverc};

/// The program the entry starts: the installed one.
pub const PROGRAM: &str = match option_env!("KONEDRIVE_INSTALLED_PROGRAM") {
    Some(program) => program,
    None => "/usr/bin/konedrive",
};

/// `program` as an `Exec=` argument (Desktop Entry spec): quoted when it holds a reserved
/// character, with `"`, `` ` ``, `$` and `\` escaped; a literal `%` is `%%`.
pub fn exec_argument(program: &str) -> String {
    const RESERVED: &str = " \t\n\"'\\><~|&;$*?#()`";
    let quoted = if program.chars().any(|c| RESERVED.contains(c)) {
        // The string escape (\\ for \) applies before the quoting rule, so an escaped
        // character takes two backslashes, and a backslash four.
        let mut quoted = String::from("\"");
        for c in program.chars() {
            match c {
                '\\' => quoted.push_str("\\\\\\\\"),
                '"' | '`' | '$' => {
                    quoted.push_str("\\\\");
                    quoted.push(c);
                }
                c => quoted.push(c),
            }
        }
        quoted.push('"');
        quoted
    } else {
        program.to_owned()
    };
    quoted.replace('%', "%%")
}

/// The entry's text.
pub fn entry(program: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=KOneDrive\nComment=OneDrive for KDE, in the system tray\nExec={} --background\n\
         Icon=folder-cloud\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_argument(program)
    )
}

/// The autostart entry and the choice kept.
pub struct Autostart {
    pub entry_path: PathBuf,
    pub program: String,
    pub config: Konedriverc,
}

impl Autostart {
    /// The user's.
    pub fn user() -> Self {
        Self {
            entry_path: konedriverc::config_dir().join("autostart/org.konedrive.KOneDrive.desktop"),
            program: PROGRAM.to_owned(),
            config: Konedriverc::user(),
        }
    }

    pub fn enabled(&self) -> bool {
        self.entry_path.exists()
    }

    /// Writes or removes the entry; why not, when it could not.
    pub fn set_enabled(&self, enabled: bool) -> Result<(), String> {
        let path = &self.entry_path;
        if enabled {
            let dir = path.parent().unwrap_or(path);
            std::fs::create_dir_all(dir).map_err(|_| format!("Could not create the folder {}.", dir.display()))?;
            let temporary = path.with_extension("new");
            std::fs::write(&temporary, entry(&self.program))
                .and_then(|()| std::fs::rename(&temporary, path))
                .map_err(|error| format!("Could not write {}: {error}", path.display()))?;
        } else if path.exists() {
            std::fs::remove_file(path).map_err(|error| format!("Could not remove {}: {error}", path.display()))?;
        }
        // The choice, kept: the first run does not turn it on again.
        let _ = self.config.set_bool(konedriverc::START_AT_LOGIN, enabled);
        Ok(())
    }

    /// The first run: KOneDrive starts at login unless the user ever chose otherwise.
    pub fn apply_first_run_default(&self) -> Result<(), String> {
        if self.config.get(konedriverc::START_AT_LOGIN).is_some() {
            return Ok(());
        }
        self.set_enabled(true)
    }
}

#[cfg(test)]
mod tests;
