//! Profile pictures, kept in `avatar_cache` for a few days.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::accounts::store::{AccountStore, user_id};
use crate::core::Settings;
use crate::net::Request;
use crate::roblox::{api, is_place_id};
use crate::say;

const DAY: u64 = 86_400;

#[derive(Default)]
struct Work {
    running: bool,
    /// An account was added in the meantime.
    again: bool,
}

pub struct Avatars {
    folder: PathBuf,
    store: Arc<AccountStore>,
    settings: Settings,
    work: Mutex<Work>,
    /// How often a picture was replaced since the start.
    versions: Mutex<HashMap<String, u32>>,
}

fn older_than(path: &Path, days: u64) -> bool {
    let age = fs::metadata(path)
        .and_then(|data| data.modified())
        .ok()
        .and_then(|time| SystemTime::now().duration_since(time).ok());
    age.is_some_and(|age| age > Duration::from_secs(days * DAY))
}

/// Addresses of the pictures, by user ID.
fn picture_urls(user_ids: &[String]) -> HashMap<String, String> {
    let mut urls = HashMap::new();
    for batch in user_ids.chunks(100) {
        let url = format!(
            "https://thumbnails.roblox.com/v1/users/avatar-headshot?userIds={}&size=100x100&format=Png\
             &isCircular=true",
            batch.join(",")
        );
        let Ok(reply) = Request::get(&url).timeout(6).send() else { continue };
        let answer = if reply.ok() { reply.json().unwrap_or_default() } else { continue };
        for entry in answer.get("data").and_then(Value::as_array).into_iter().flatten() {
            let id = entry.get("targetId").and_then(Value::as_u64);
            let image = entry.get("imageUrl").and_then(Value::as_str).filter(|url| !url.is_empty());
            if let (Some(id), Some(image)) = (id, image) {
                urls.insert(id.to_string(), image.to_owned());
            }
        }
    }
    urls
}

impl Avatars {
    pub fn new(data_dir: &Path, store: Arc<AccountStore>, settings: Settings) -> Self {
        Self {
            folder: data_dir.join("avatar_cache"),
            store,
            settings,
            work: Mutex::default(),
            versions: Mutex::default(),
        }
    }

    fn path(&self, user_id: &str) -> PathBuf {
        self.folder.join(format!("{user_id}.png"))
    }

    /// Changes when a new picture was downloaded.
    pub fn version(&self, user_id: &str) -> u32 {
        let versions = self.versions.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        versions.get(user_id).copied().unwrap_or(0)
    }

    pub fn read(&self, user_id: &str) -> Option<Vec<u8>> {
        is_place_id(user_id).then(|| fs::read(self.path(user_id)).ok()).flatten()
    }

    /// Days a picture is used. Zero means forever.
    fn cache_days(&self) -> u64 {
        self.settings.integer("avatar_cache_days", 7, 0..=365) as u64
    }

    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether the work can begin. When it is running already, it is done once more afterwards.
    fn begin(&self) -> bool {
        let mut work = self.work();
        work.again = work.running;
        !std::mem::replace(&mut work.running, true)
    }

    /// Whether the work has to be done once more.
    fn go_on(&self) -> bool {
        let mut work = self.work();
        work.running = std::mem::take(&mut work.again);
        work.running
    }

    /// Downloads missing and old pictures in the background. `ready` runs after each one.
    pub fn sync(self: &Arc<Self>, ready: impl Fn() + Send + Sync + 'static) {
        if !self.begin() {
            return;
        }
        let avatars = self.clone();
        let work = move || {
            loop {
                avatars.run(&ready);
                if !avatars.go_on() {
                    return;
                }
            }
        };
        if thread::Builder::new().name("avatars".into()).spawn(work).is_err() {
            *self.work() = Work::default();
        }
    }

    fn run(&self, ready: &(dyn Fn() + Sync)) {
        self.find_user_ids();
        let ids: Vec<String> =
            self.store.accounts().into_iter().map(|account| account.user_id).filter(|id| is_place_id(id)).collect();
        self.delete_unused(&ids);
        let days = self.cache_days();
        let mut wanted: Vec<String> = ids
            .into_iter()
            .filter(|id| {
                let path = self.path(id);
                !path.exists() || (days > 0 && older_than(&path, days))
            })
            .collect();
        wanted.sort();
        wanted.dedup();
        if wanted.is_empty() {
            return;
        }
        let urls = picture_urls(&wanted);
        self.remember_urls(&urls);
        let queue = Mutex::new(urls.into_iter());
        let next = || queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).next();
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while let Some((id, url)) = next() {
                        if self.download(&id, &url) {
                            ready();
                        }
                    }
                });
            }
        });
    }

    fn download(&self, user_id: &str, url: &str) -> bool {
        let Ok(reply) = Request::get(url).timeout(8).send() else { return false };
        if reply.status != 200 || reply.body.is_empty() {
            return false;
        }
        let saved = fs::create_dir_all(&self.folder).and_then(|()| fs::write(self.path(user_id), &reply.body));
        if let Err(error) = saved {
            say!("[WARNING] An avatar could not be saved: {error}");
            return false;
        }
        let mut versions = self.versions.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *versions.entry(user_id.to_owned()).or_default() += 1;
        true
    }

    /// Accounts from old versions can be saved without their user ID.
    fn find_user_ids(&self) {
        let records = self.store.records();
        let unknown = records
            .iter()
            .filter(|(_, record)| record.as_object().is_some_and(|record| user_id(record).is_none()));
        let mut found = Vec::new();
        for (name, _) in unknown {
            if let Some(id) = api::user_id_of(name) {
                found.push((name.clone(), id));
            }
        }
        if found.is_empty() {
            return;
        }
        let saved = self.store.change(|accounts| {
            for (name, id) in &found {
                if let Some(record) = accounts.get_mut(name).and_then(Value::as_object_mut) {
                    record.insert("user_id".into(), (*id).into());
                }
            }
        });
        if let Err(error) = saved {
            say!("[WARNING] User IDs could not be saved: {error}");
        }
    }

    fn remember_urls(&self, urls: &HashMap<String, String>) {
        let saved = self.store.change(|accounts| {
            for record in accounts.values_mut().filter_map(Value::as_object_mut) {
                if let Some(url) = user_id(record).and_then(|id| urls.get(&id)) {
                    record.insert("avatar_url".into(), url.as_str().into());
                }
            }
        });
        if let Err(error) = saved {
            say!("[WARNING] Avatar addresses could not be saved: {error}");
        }
    }

    /// Pictures of removed accounts are deleted after a while.
    fn delete_unused(&self, used: &[String]) {
        let days = self.cache_days();
        if days == 0 || used.is_empty() {
            return;
        }
        for entry in fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let is_picture = path.extension().is_some_and(|extension| extension == "png");
            if is_picture && !used.contains(&id) && older_than(&path, days * 4) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::cookies::new_record;
    use crate::net::testing::{reply, set};

    #[test]
    fn missing_pictures_are_found_and_saved() {
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        store.insert("A", new_record("A", "c", 12, ""), true).unwrap();
        let avatars = Avatars::new(folder.path(), store.clone(), Settings::new(folder.path()));
        set(|request| {
            assert!(request.url.contains("userIds=12&"));
            reply(200, r#"{"data":[{"targetId":12,"imageUrl":"https://tr.rbxcdn.com/a"}]}"#)
        });
        let urls = picture_urls(&["12".into()]);
        avatars.remember_urls(&urls);
        assert_eq!(store.get("A").unwrap().avatar_url, "https://tr.rbxcdn.com/a");

        set(|_| reply(200, "picture"));
        assert!(avatars.download("12", "https://tr.rbxcdn.com/a"));
        assert_eq!((avatars.version("12"), avatars.read("12").unwrap()), (1, b"picture".to_vec()));
        assert!(avatars.read("../12").is_none());
    }

    #[test]
    fn accounts_added_during_a_download_are_not_forgotten() {
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(AccountStore::open(folder.path(), None).unwrap());
        let avatars = Avatars::new(folder.path(), store, Settings::new(folder.path()));
        assert!(avatars.begin());
        assert!(!avatars.begin() && !avatars.begin());
        assert!(avatars.go_on());
        assert!(!avatars.go_on());
        assert!(avatars.begin());
    }
}
