//! Adding a OneDrive while its sign-in waits in the browser: [`SignInWait`], from
//! `Accounts.SignIn` to the `SignInFinished` of its number, and how it ended ([`SignInEnd`]).

use std::collections::HashMap;

use konedrive_dbus::sign_in;

/// How an adding ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInEnd {
    /// The account at this path was made, and is in `List`.
    Added(String),
    /// Nothing was added; with why, when it is not the user's cancel.
    NotAdded(Option<String>),
}

/// What the wait asks for next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInStep {
    /// Nothing yet.
    Wait,
    /// Open the sign-in page in the browser.
    Open(String),
    /// `Accounts.CancelSignIn` of this number.
    Cancel(u32),
    /// The adding is over.
    End(SignInEnd),
}

/// A `SignInFinished`, kept until `SignIn`'s answer says whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Finished {
    outcome: String,
    message: String,
    account: String,
}

/// One adding of a OneDrive, numbered `attempt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInWait {
    pub attempt: u64,
    /// The number `SignIn` answered with; `None` until it answered.
    number: Option<u32>,
    /// What ended before `SignIn` answered, by number.
    early: HashMap<u32, Finished>,
    /// Cancel was pressed.
    cancel_requested: bool,
    /// Signed in: the account that waits for its row in `List`.
    awaited: Option<String>,
    /// The sign-in page, to copy.
    pub url: String,
    /// It signs in with an app registration of the user's own.
    pub own_application: bool,
}

/// Why an adding failed with no word of its own.
const NOT_ADDED: &str = "The account could not be added.";

impl SignInWait {
    pub fn new(attempt: u64) -> Self {
        Self {
            attempt,
            number: None,
            early: HashMap::new(),
            cancel_requested: false,
            awaited: None,
            url: String::new(),
            own_application: false,
        }
    }

    /// `SignIn` answered with the sign-in's number and its page.
    pub fn started(&mut self, number: u32, url: String, present: &dyn Fn(&str) -> bool) -> SignInStep {
        self.number = Some(number);
        // The daemon may have said how it ended before this answer came.
        let early = self.early.remove(&number);
        self.early.clear();
        if let Some(early) = early {
            return self.ended(early, present);
        }
        if self.cancel_requested {
            return SignInStep::Cancel(number);
        }
        self.url = url.clone();
        SignInStep::Open(url)
    }

    /// `SignIn` failed.
    pub fn failed(&mut self, error: &str) -> SignInStep {
        if self.cancel_requested {
            // Cancel was pressed first: nothing to cancel, and nothing to say.
            return SignInStep::End(SignInEnd::NotAdded(None));
        }
        let error = if error.is_empty() { NOT_ADDED } else { error };
        SignInStep::End(SignInEnd::NotAdded(Some(error.to_owned())))
    }

    /// `SignInFinished` of `number`: this adding's, an early one, or another client's.
    pub fn finished(&mut self, number: u32, outcome: &str, message: &str, account: &str, present: &dyn Fn(&str) -> bool) -> SignInStep {
        let finished = Finished { outcome: outcome.to_owned(), message: message.to_owned(), account: account.to_owned() };
        match self.number {
            None => {
                self.early.insert(number, finished);
                SignInStep::Wait
            }
            Some(own) if own == number && self.awaited.is_none() => self.ended(finished, present),
            Some(_) => SignInStep::Wait,
        }
    }

    fn ended(&mut self, finished: Finished, present: &dyn Fn(&str) -> bool) -> SignInStep {
        match finished.outcome.as_str() {
            sign_in::SIGNED_IN => {
                // List changes before the signal is sent; waited for all the same.
                let shown = present(&finished.account);
                self.awaited = Some(finished.account.clone());
                if shown {
                    SignInStep::End(SignInEnd::Added(finished.account))
                } else {
                    SignInStep::Wait
                }
            }
            sign_in::CANCELLED => SignInStep::End(SignInEnd::NotAdded(None)),
            sign_in::ALREADY_ADDED => {
                SignInStep::End(SignInEnd::NotAdded(Some(format!("This account is already added as {}.", finished.message))))
            }
            _ => {
                let error = if finished.message.is_empty() { NOT_ADDED.to_owned() } else { finished.message };
                SignInStep::End(SignInEnd::NotAdded(Some(error)))
            }
        }
    }

    /// `List` changed: the account signed in may be there now.
    pub fn listed(&self, present: &dyn Fn(&str) -> bool) -> SignInStep {
        match &self.awaited {
            Some(path) if present(path) => SignInStep::End(SignInEnd::Added(path.clone())),
            _ => SignInStep::Wait,
        }
    }

    /// Cancel was pressed.
    pub fn cancel(&mut self) -> SignInStep {
        self.cancel_requested = true;
        match self.number {
            // SignIn is still on its way: cancelled as soon as it has a number.
            None => SignInStep::Wait,
            // Signed in already; only its row has not come.
            Some(_) if self.awaited.is_some() => SignInStep::End(SignInEnd::NotAdded(None)),
            Some(number) => SignInStep::Cancel(number),
        }
    }

    /// `CancelSignIn` got no answer: nothing more will come.
    pub fn cancel_failed(&self, number: u32) -> SignInStep {
        if self.number == Some(number) && self.awaited.is_none() {
            SignInStep::End(SignInEnd::NotAdded(None))
        } else {
            SignInStep::Wait
        }
    }

    /// The daemon left the bus: its sign-in went with it, and it sends no `SignInFinished`.
    pub fn service_gone(&self) -> SignInStep {
        if self.cancel_requested {
            SignInStep::End(SignInEnd::NotAdded(None))
        } else {
            SignInStep::End(SignInEnd::NotAdded(Some(
                "The KOneDrive service stopped before the account was added. Sign in again.".to_owned(),
            )))
        }
    }
}

#[cfg(test)]
mod tests;
