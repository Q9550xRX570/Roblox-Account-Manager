//! Browsers that are used to sign in.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::creator::CreatorOptions;
use crate::accounts::store::AccountStore;
use crate::core::{Failure, Outcome, Settings};

pub struct Browsers {
    store: Arc<AccountStore>,
    settings: Settings,
    data_dir: PathBuf,
}

impl Browsers {
    pub fn new(data_dir: &Path, store: Arc<AccountStore>, settings: Settings) -> Self {
        Self {
            store,
            settings,
            data_dir: data_dir.to_owned(),
        }
    }

    pub fn open_home(&self, username: &str) -> Outcome {
        Err(Failure::new("TODO", "TODO", username))
    }

    pub fn add_account(&self, javascript: &str) -> Outcome<String> {
        Err(Failure::new("TODO", "TODO", javascript))
    }

    pub fn import(&self, pairs: &[(String, String)]) -> Outcome<String> {
        Err(Failure::new("TODO", "TODO", pairs.len().to_string()))
    }

    pub fn create(&self, amount: usize, _options: &CreatorOptions) -> Outcome<String> {
        Err(Failure::new("TODO", "TODO", amount.to_string()))
    }
}
