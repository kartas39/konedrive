//! The accounts the daemon has, in its order, and what the window does with them as a whole:
//! [`AccountList`]. It holds an [`AccountRecord`] per account, the one shown, the adding of a
//! OneDrive under way, the removal under way, and what `org.konedrive.Accounts` says.

use zbus::zvariant::OwnedObjectPath;

use crate::account_connection::AccountEvent;
use crate::account_record::{AccountRecord, Effects};
use crate::app_registration::AppRegistration;
use crate::daemon_connection::{Call, DaemonCall, DaemonEvent};
use crate::properties::{get, take, Properties};
use crate::sign_in_wait::{FailedSignIn, ServiceBuild, SignInEnd, SignInRequest, SignInStep, SignInWait};

/// What a change of the list asks for.
#[derive(Debug, Default, PartialEq)]
pub struct ListEffects {
    pub calls: Vec<Call>,
    /// A page to open in the browser.
    pub open: Option<String>,
    /// An account was added: it is shown, with the dialog that picks its folder.
    pub added: Option<OwnedObjectPath>,
    /// The id of the account chosen, to keep in konedriverc.
    pub remember: Option<String>,
}

impl ListEffects {
    fn of(path: &OwnedObjectPath, effects: Effects) -> Self {
        Self {
            calls: effects.calls.into_iter().map(|call| Call::Account(path.clone(), call)).collect(),
            open: effects.open,
            added: None,
            remember: None,
        }
    }

    fn call(call: DaemonCall) -> Self {
        Self { calls: vec![Call::Daemon(call)], ..Self::default() }
    }

    fn and(mut self, other: ListEffects) -> Self {
        self.calls.extend(other.calls);
        self.open = other.open.or(self.open);
        self.added = other.added.or(self.added);
        self.remember = other.remember.or(self.remember);
        self
    }
}

/// The accounts, the one shown, and what is under way for them as a whole.
#[derive(Debug, Clone)]
pub struct AccountList {
    /// `Accounts` answered, and its owner has not left since.
    pub service_available: bool,
    build_known: bool,
    daemon_version: String,
    daemon_commit: String,
    /// This build's version and commit.
    version: String,
    commit: String,

    pub pause_on_metered: bool,
    pub on_battery: String,
    /// `Accounts.Proxy`: `system`, `none` or `manual`.
    pub proxy: String,
    /// `Accounts.ProxyAddress`: the manual proxy's address kept; empty for none.
    pub proxy_address: String,
    /// Manual was chosen with no address kept: Settings shows Manual and its empty field,
    /// whatever `proxy` says, until the service goes through an address given.
    pub manual_proxy_wanted: bool,
    /// `Accounts.CheckVersions`; `None` until the service says.
    pub check_versions: Option<bool>,
    /// `Accounts.NewerRelease`: a release newer than the service, its version and its page;
    /// both empty for none.
    pub newer_release: (String, String),
    /// Trouble that belongs to no account.
    pub last_error: String,
    /// What the last change of a setting could not do.
    pub action_error: String,

    records: Vec<AccountRecord>,
    /// The account shown.
    current: Option<OwnedObjectPath>,
    /// The id kept in konedriverc: shown whenever it is there.
    remembered: String,

    attempt: u64,
    /// The adding of a OneDrive under way.
    pub adding: Option<SignInWait>,
    /// The last adding, when it added nothing and not by the user's cancel.
    pub failed_sign_in: Option<FailedSignIn>,

    /// The account being removed: one at a time.
    pub removing: Option<OwnedObjectPath>,
    /// The account whose removal was refused, and why.
    pub remove_failed: Option<OwnedObjectPath>,
    pub remove_error: String,
}

impl AccountList {
    /// No account yet; `remembered` is the id kept in konedriverc, `version` and `commit` this
    /// build's.
    pub fn new(remembered: String, version: &str, commit: &str) -> Self {
        Self {
            service_available: false,
            build_known: false,
            daemon_version: String::new(),
            daemon_commit: String::new(),
            version: version.to_owned(),
            commit: commit.to_owned(),
            pause_on_metered: true,
            on_battery: "power-saver".to_owned(),
            proxy: "system".to_owned(),
            proxy_address: String::new(),
            manual_proxy_wanted: false,
            check_versions: None,
            newer_release: Default::default(),
            last_error: String::new(),
            action_error: String::new(),
            records: Vec::new(),
            current: None,
            remembered,
            attempt: 0,
            adding: None,
            failed_sign_in: None,
            removing: None,
            remove_failed: None,
            remove_error: String::new(),
        }
    }

    pub fn records(&self) -> &[AccountRecord] {
        &self.records
    }

    pub fn record(&self, path: &str) -> Option<&AccountRecord> {
        self.records.iter().find(|record| record.path.as_str() == path)
    }

    pub fn record_mut(&mut self, path: &str) -> Option<&mut AccountRecord> {
        self.records.iter_mut().find(|record| record.path.as_str() == path)
    }

    pub fn records_mut(&mut self) -> impl Iterator<Item = &mut AccountRecord> {
        self.records.iter_mut()
    }

    /// The account shown.
    pub fn current(&self) -> Option<&AccountRecord> {
        self.current.as_ref().and_then(|path| self.record(path.as_str()))
    }

    pub fn current_mut(&mut self) -> Option<&mut AccountRecord> {
        let path = self.current.clone()?;
        self.record_mut(path.as_str())
    }

    /// The account at `path` acts, giving `effects`.
    pub fn effects_of(path: &OwnedObjectPath, effects: Effects) -> ListEffects {
        ListEffects::of(path, effects)
    }

    /// "Version 0.2.5": this build's.
    pub fn version_line(&self) -> String {
        format!("Version {}", self.version)
    }

    /// The running service is another build: installed, not restarted. Empty otherwise.
    pub fn daemon_build_mismatch(&self) -> String {
        if !self.service_available || self.service_build() == ServiceBuild::Same {
            return String::new();
        }
        if self.daemon_version.is_empty() {
            return "Service: an older version — restart it to use this version".to_owned();
        }
        format!("Service: {} — restart it to use this version", self.daemon_version)
    }

    /// Whether the service is this window's build; one not heard from yet counts as the same.
    fn service_build(&self) -> ServiceBuild {
        if self.build_known && (self.daemon_version != self.version || self.daemon_commit != self.commit) {
            ServiceBuild::Other
        } else {
            ServiceBuild::Same
        }
    }

    /// Takes one event of `Accounts` or of the daemon's owner.
    pub fn apply_daemon(&mut self, event: DaemonEvent) -> ListEffects {
        match event {
            DaemonEvent::Fetched(Err(_)) => {
                self.build_known = false;
                self.set_service_available(false)
            }
            DaemonEvent::Fetched(Ok(properties)) => {
                // A daemon from before Version and Commit has neither: another build.
                self.daemon_version.clear();
                self.daemon_commit.clear();
                take(&properties, "Version", &mut self.daemon_version);
                take(&properties, "Commit", &mut self.daemon_commit);
                self.build_known = true;
                let effects = self.apply_properties(&properties);
                effects.and(self.set_service_available(true))
            }
            DaemonEvent::Changed { properties, invalidated } => {
                let effects = self.apply_properties(&properties);
                if invalidated {
                    return effects.and(ListEffects::call(DaemonCall::Fetch));
                }
                effects
            }
            DaemonEvent::OwnerChanged(true) => {
                let mut effects = ListEffects::call(DaemonCall::Fetch);
                for record in &mut self.records {
                    let path = record.path.clone();
                    effects = effects.and(ListEffects::of(&path, record.fetch()));
                }
                effects
            }
            DaemonEvent::OwnerChanged(false) => {
                self.build_known = false;
                for record in &mut self.records {
                    record.service_gone();
                }
                self.set_service_available(false)
            }
            DaemonEvent::SignInFinished { number, outcome, message, account } => {
                let present = self.presence();
                let Some(wait) = self.adding.as_mut() else { return ListEffects::default() };
                let step = wait.finished(number, &outcome, &message, &account, &present);
                self.step(step)
            }
            DaemonEvent::SignInStarted { attempt, answer } => {
                let present = self.presence();
                let service = self.service_build();
                let Some(wait) = self.adding.as_mut().filter(|wait| wait.attempt == attempt) else {
                    // An answer for an adding that has ended.
                    return ListEffects::default();
                };
                let step = match answer {
                    Ok((number, url)) => wait.started(number, url, &present),
                    Err(error) => wait.failed(&error, service),
                };
                self.step(step)
            }
            DaemonEvent::SignInCancelled { number, answer } => {
                let Some(wait) = self.adding.as_ref() else { return ListEffects::default() };
                // The daemon says how the sign-in ended with SignInFinished, whatever this
                // answers; with no answer, nothing more will come.
                match answer {
                    Ok(_) => ListEffects::default(),
                    Err(_) => {
                        let step = wait.cancel_failed(number);
                        self.step(step)
                    }
                }
            }
            DaemonEvent::SettingSet(answer) => {
                if let Err(error) = answer {
                    self.action_error = error;
                }
                ListEffects::default()
            }
            DaemonEvent::Removed { path: _, answer } => {
                let path = self.removing.take();
                if let Err(error) = answer {
                    self.remove_failed = path;
                    self.remove_error = error;
                }
                ListEffects::default()
            }
        }
    }

    /// Takes one event of the account at `path`; an account no longer listed has none.
    pub fn apply_account(&mut self, path: &OwnedObjectPath, event: AccountEvent) -> ListEffects {
        match self.record_mut(path.as_str()) {
            Some(record) => {
                let effects = record.apply(event);
                ListEffects::of(path, effects)
            }
            None => ListEffects::default(),
        }
    }

    fn presence(&self) -> impl Fn(&str) -> bool {
        let paths: Vec<String> = self.records.iter().map(|record| record.path.to_string()).collect();
        move |path: &str| paths.iter().any(|known| known == path)
    }

    fn apply_properties(&mut self, properties: &Properties) -> ListEffects {
        take(properties, "LastError", &mut self.last_error);
        take(properties, "OnBattery", &mut self.on_battery);
        take(properties, "PauseOnMetered", &mut self.pause_on_metered);
        take(properties, "Proxy", &mut self.proxy);
        take(properties, "ProxyAddress", &mut self.proxy_address);
        if self.proxy == "manual" {
            self.manual_proxy_wanted = false;
        }
        if let Some(on) = get(properties, "CheckVersions") {
            self.check_versions = Some(on);
        }
        take(properties, "NewerRelease", &mut self.newer_release);
        let mut list: Option<Vec<OwnedObjectPath>> = None;
        if let Some(value) = properties.get("List").and_then(|value| value.try_clone().ok()) {
            list = Vec::<OwnedObjectPath>::try_from(value).ok();
        }
        match list {
            Some(list) => self.follow(list),
            None => ListEffects::default(),
        }
    }

    fn set_service_available(&mut self, available: bool) -> ListEffects {
        if self.service_available == available {
            return ListEffects::default();
        }
        self.service_available = available;
        if available {
            return ListEffects::default();
        }
        match &self.adding {
            Some(wait) => {
                let step = wait.service_gone();
                self.step(step)
            }
            None => ListEffects::default(),
        }
    }

    /// Follows `List`: records for the new accounts, none for the ones gone, in its order.
    fn follow(&mut self, list: Vec<OwnedObjectPath>) -> ListEffects {
        let mut effects = ListEffects::default();
        let mut records = Vec::with_capacity(list.len());
        let mut old = std::mem::take(&mut self.records);
        for path in list {
            match old.iter().position(|record| record.path == path) {
                Some(index) => records.push(old.remove(index)),
                None => {
                    let mut record = AccountRecord::new(path.clone());
                    effects = effects.and(ListEffects::of(&path, record.fetch()));
                    records.push(record);
                }
            }
        }
        self.records = records;
        if let Some(wait) = &self.adding {
            let step = wait.listed(&self.presence());
            effects = effects.and(self.step(step));
        }
        self.reconsider();
        effects
    }

    /// The account shown, once the list changed: the remembered one whenever it is there, else
    /// the one shown if it is still there, else the first.
    fn reconsider(&mut self) {
        let remembered = self.records.iter().find(|record| record.id == self.remembered).map(|record| record.path.clone());
        let kept = self.current.clone().filter(|path| self.record(path.as_str()).is_some());
        self.current = remembered.or(kept).or_else(|| self.records.first().map(|record| record.path.clone()));
    }

    /// Shows the account at `path`, and remembers it.
    pub fn select(&mut self, path: &str) -> ListEffects {
        let id = self.record(path).map(|record| record.id.clone()).unwrap_or_else(|| path.rsplit('/').next().unwrap_or_default().to_owned());
        let mut effects = ListEffects::default();
        if id != self.remembered {
            self.remembered = id.clone();
            effects.remember = Some(id);
        }
        if let Some(record) = self.record(path) {
            self.current = Some(record.path.clone());
        }
        effects
    }

    fn step(&mut self, step: SignInStep) -> ListEffects {
        match step {
            SignInStep::Wait => ListEffects::default(),
            SignInStep::Open(url) => ListEffects { open: Some(url), ..ListEffects::default() },
            SignInStep::Cancel(number) => ListEffects::call(DaemonCall::CancelSignIn { number }),
            SignInStep::End(end) => {
                let wait = self.adding.take();
                match end {
                    SignInEnd::NotAdded(why) => {
                        self.failed_sign_in = why.zip(wait).map(|(why, wait)| FailedSignIn { why, request: wait.request });
                        ListEffects::default()
                    }
                    SignInEnd::Added(path) => {
                        self.failed_sign_in = None;
                        let mut effects = self.select(&path);
                        effects.added = self.record(&path).map(|record| record.path.clone());
                        effects
                    }
                }
            }
        }
    }

    /// Adding a OneDrive with `registration`, KOneDrive's own when its client ID is empty, in
    /// `mode`, read-only or read-write: Microsoft's sign-in in the browser, and a wait for it.
    pub fn add_account(&mut self, registration: &AppRegistration, mode: &str) -> ListEffects {
        if self.adding.is_some() {
            return ListEffects::default();
        }
        self.attempt += 1;
        let registration =
            AppRegistration { client_id: registration.client_id.trim().to_owned(), tenant: registration.tenant.trim().to_owned() };
        let request = SignInRequest { registration: registration.clone(), mode: mode.to_owned() };
        self.adding = Some(SignInWait::new(self.attempt, request));
        self.failed_sign_in = None;
        ListEffects::call(DaemonCall::SignIn { attempt: self.attempt, registration, mode: mode.to_owned() })
    }

    /// Cancel of the adding.
    pub fn cancel_add(&mut self) -> ListEffects {
        let Some(wait) = self.adding.as_mut() else { return ListEffects::default() };
        let step = wait.cancel();
        self.step(step)
    }

    pub fn clear_failed_sign_in(&mut self) {
        if self.adding.is_none() {
            self.failed_sign_in = None;
        }
    }

    /// Disconnects the account at `path`: one removal at a time.
    pub fn remove(&mut self, path: &OwnedObjectPath) -> ListEffects {
        if self.removing.is_some() {
            return ListEffects::default();
        }
        self.removing = Some(path.clone());
        self.remove_failed = None;
        self.remove_error.clear();
        ListEffects::call(DaemonCall::Remove(path.clone()))
    }

    pub fn set_pause_on_metered(&mut self, on: bool) -> ListEffects {
        self.action_error.clear();
        ListEffects::call(DaemonCall::SetPauseOnMetered(on))
    }

    pub fn set_on_battery(&mut self, choice: &str) -> ListEffects {
        self.action_error.clear();
        ListEffects::call(DaemonCall::SetOnBattery(choice.to_owned()))
    }

    pub fn set_check_versions(&mut self, on: bool) -> ListEffects {
        self.action_error.clear();
        ListEffects::call(DaemonCall::SetCheckVersions(on))
    }

    /// `system`, `none` or `manual`, chosen in Settings. Manual with no address kept asks the
    /// service nothing: Settings waits for an address ([`give_proxy_address`](Self::give_proxy_address)).
    pub fn choose_proxy(&mut self, choice: &str) -> ListEffects {
        self.action_error.clear();
        self.manual_proxy_wanted = choice == "manual" && self.proxy_address.is_empty();
        if self.manual_proxy_wanted {
            return ListEffects::default();
        }
        ListEffects::call(DaemonCall::SetProxy(choice.to_owned()))
    }

    /// The manual proxy's address as typed, at Enter or as its field loses the focus: given
    /// to the service, unless it is empty or the one gone through already.
    pub fn give_proxy_address(&mut self, typed: &str) -> ListEffects {
        let typed = typed.trim();
        if typed.is_empty() || (self.proxy == "manual" && typed == self.proxy_address) {
            return ListEffects::default();
        }
        self.action_error.clear();
        ListEffects::call(DaemonCall::SetProxy(typed.to_owned()))
    }

    /// The choice Settings shows: Manual while it waits for an address, the service's
    /// otherwise.
    pub fn shown_proxy(&self) -> &str {
        if self.manual_proxy_wanted {
            "manual"
        } else {
            &self.proxy
        }
    }

    /// Why `label` cannot be the name of an account (the one at `except` aside); empty when it
    /// can. The daemon's rules (`konedrive_dbus::LABEL_RULE`), in the window's words.
    pub fn label_problem(&self, label: &str, except: &str) -> String {
        let name = label.trim();
        if name.is_empty() {
            return "Enter a name for the account.".to_owned();
        }
        if name.chars().count() > 40 {
            return "A name can be at most 40 characters long.".to_owned();
        }
        if name.contains('/') {
            return "A name cannot contain “/”.".to_owned();
        }
        if name.chars().any(char::is_control) {
            return "A name cannot contain control characters.".to_owned();
        }
        if name.len() == 12 && name.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return "A name cannot be 12 hexadecimal digits: that is what an account ID looks like.".to_owned();
        }
        let taken = self
            .records
            .iter()
            .find(|record| record.path.as_str() != except && record.label().to_lowercase() == name.to_lowercase());
        match taken {
            Some(record) => format!("Another account is already called {}.", record.label()),
            None => String::new(),
        }
    }
}

#[cfg(test)]
mod tests;
