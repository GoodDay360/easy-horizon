//! easy-horizon: offline names. They play with no Microsoft account and no session, on
//! single-player and offline-mode servers. `Accounts` keeps them (its `offline` and
//! `offline_selected` fields, the only part of this in upstream's account.rs besides the calls).
use crate::account::{Accounts, GameSession};

/// Why `name` can't be an offline name, if it can't: 3 to 16 characters, letters,
/// digits and `_` only (what vanilla servers accept).
pub fn valid_offline_name(name: &str) -> Result<(), String> {
    let len = name.chars().count();
    if !(3..=16).contains(&len) {
        return Err(crate::i18n::tr("An offline name has 3 to 16 characters.").into());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(
            crate::i18n::tr("An offline name has only letters, digits and _.").into(),
        );
    }
    Ok(())
}

/// The game session for an offline name: no session file, no owner gate.
pub(crate) fn game(name: &str) -> GameSession {
    GameSession {
        name: Some(name.to_owned()),
        ..GameSession::default()
    }
}

impl Accounts {
    /// the offline name that plays, if one does (and is still in the list).
    pub fn offline_selected(&self) -> Option<&str> {
        let chosen = self.offline_selected.as_deref()?;
        self.offline
            .iter()
            .find(|n| n.eq_ignore_ascii_case(chosen))
            .map(String::as_str)
    }

    /// an offline name as it is kept, found in any case.
    pub fn find_offline(&self, who: &str) -> Option<&str> {
        self.offline
            .iter()
            .find(|n| n.eq_ignore_ascii_case(who))
            .map(String::as_str)
    }

    /// keeps a new offline name (one there in another case stays as it was) and
    /// plays as it. Returns the name as kept.
    pub fn add_offline(&mut self, name: &str) -> Result<String, String> {
        let name = name.trim();
        valid_offline_name(name)?;
        let kept = match self.find_offline(name) {
            Some(n) => n.to_owned(),
            None => {
                self.offline.push(name.to_owned());
                name.to_owned()
            }
        };
        self.offline_selected = Some(kept.clone());
        Ok(kept)
    }

    /// plays as the offline name `name`.
    pub fn play_offline(&mut self, name: &str) -> Result<(), String> {
        let kept = self
            .find_offline(name)
            .ok_or_else(|| crate::i18n::tr("There is no such offline name.").to_string())?
            .to_owned();
        self.offline_selected = Some(kept);
        Ok(())
    }

    /// forgets an offline name; if it played, the Microsoft account selected
    /// before plays again, or with none signed in, the first offline name left.
    pub fn remove_offline(&mut self, name: &str) {
        self.offline.retain(|n| !n.eq_ignore_ascii_case(name));
        if self.offline_selected().is_none() {
            self.offline_selected = if self.accounts.is_empty() {
                self.offline.first().cloned()
            } else {
                None
            };
        }
    }
}
