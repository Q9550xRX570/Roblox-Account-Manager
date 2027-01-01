//! Encrypts the account file. The format is the one of the Python version, both can
//! open each other's files.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use aes_gcm::aead::consts::U16;
use aes_gcm::aes::Aes256;
use aes_gcm::{AeadInOut, AesGcm, KeyInit, Nonce, Tag};
use base64::Engine as _;
use base64::alphabet;
use base64::engine::{GeneralPurpose, GeneralPurposeConfig};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::core::{atomic, json as text};
use crate::platform::machine;
use crate::say;

const HARDWARE_SALT: &[u8] = b"roblox_account_manager_salt_v1";
const ITERATIONS: u32 = 100_000;

/// PyCryptodome uses 16 byte nonces.
type Cipher = AesGcm<Aes256, U16>;
type Key = [u8; 32];

const BASE64: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecryptError {
    /// The stored data itself is damaged.
    Malformed(&'static str),
    /// Neither the current nor an older key fits.
    Hardware,
    Password,
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("the system provides random numbers");
    bytes
}

fn derive(secret: &[u8], salt: &[u8]) -> Key {
    let mut key = [0; 32];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(secret, salt, ITERATIONS, &mut key);
    key
}

fn seal(key: &Key, data: &Value) -> Map<String, Value> {
    let plain = match data {
        Value::String(plain) => plain.clone(),
        other => text::pretty(other),
    };
    let nonce = Nonce::<U16>::from(random_bytes::<16>());
    let mut buffer = plain.into_bytes();
    let tag = Cipher::new(&(*key).into())
        .encrypt_inout_detached(&nonce, b"", buffer.as_mut_slice().into())
        .expect("account data is far below the size limit");
    let encode = |bytes: &[u8]| Value::from(BASE64.encode(bytes));
    Map::from_iter([
        ("nonce".to_owned(), encode(&nonce)),
        ("tag".to_owned(), encode(&tag)),
        ("ciphertext".to_owned(), encode(&buffer)),
    ])
}

struct Sealed {
    nonce: Vec<u8>,
    tag: Vec<u8>,
    data: Vec<u8>,
}

fn unpack(package: &Value) -> Result<Sealed, DecryptError> {
    let fields = package
        .as_object()
        .ok_or(DecryptError::Malformed("The encrypted payload is not an object."))?;
    let field = |key: &str| {
        let encoded = fields.get(key).and_then(Value::as_str).ok_or(DecryptError::Malformed(
            "The encrypted payload is missing required fields.",
        ))?;
        BASE64.decode(encoded).map_err(|_| {
            DecryptError::Malformed("The encrypted payload contains invalid encoded data.")
        })
    };
    Ok(Sealed { nonce: field("nonce")?, tag: field("tag")?, data: field("ciphertext")? })
}

fn open(key: &Key, sealed: &Sealed) -> Option<Value> {
    let nonce: [u8; 16] = sealed.nonce.as_slice().try_into().ok()?;
    let tag: [u8; 16] = sealed.tag.as_slice().try_into().ok()?;
    let mut buffer = sealed.data.clone();
    Cipher::new(&(*key).into())
        .decrypt_inout_detached(
            &Nonce::<U16>::from(nonce),
            b"",
            buffer.as_mut_slice().into(),
            &Tag::from(tag),
        )
        .ok()?;
    let plain = String::from_utf8(buffer).ok()?;
    Some(serde_json::from_str(&plain).unwrap_or(Value::String(plain)))
}

fn machine_id(identifiers: &[String]) -> String {
    Sha256::digest(identifiers.join("-").as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A key that only exists on this computer.
#[derive(Clone)]
pub struct HardwareKey {
    /// What Windows says about the hardware.
    identifiers: Vec<String>,
    machine_id: String,
    key: Key,
}

impl HardwareKey {
    /// Reading the hardware takes a moment, the result is kept for the whole run.
    pub fn new() -> Self {
        static CURRENT: OnceLock<HardwareKey> = OnceLock::new();
        CURRENT.get_or_init(|| Self::from_identifiers(machine::identifiers())).clone()
    }

    fn from_identifiers(identifiers: Vec<String>) -> Self {
        let machine_id = machine_id(&identifiers);
        let key = derive(machine_id.as_bytes(), HARDWARE_SALT);
        Self { identifiers, machine_id, key }
    }

    fn open(&self, package: &Value) -> Result<Value, DecryptError> {
        let sealed = unpack(package)?;
        if let Some(data) = open(&self.key, &sealed) {
            return Ok(data);
        }
        // Older versions read the hardware differently.
        let mut tried = vec![self.machine_id.clone()];
        // When Windows did not answer completely, the key was made from the first values and these.
        let ending = [machine::host_name(), machine::architecture()];
        let partial = (0..self.identifiers.len()).map(|count| [&self.identifiers[..count], &ending].concat());
        for identifiers in partial.map(Some).chain([None]) {
            let id = machine_id(&identifiers.unwrap_or_else(machine::identifiers_v264));
            if tried.contains(&id) {
                continue;
            }
            if let Some(data) = open(&derive(id.as_bytes(), HARDWARE_SALT), &sealed) {
                return Ok(data);
            }
            tried.push(id);
        }
        Err(DecryptError::Hardware)
    }
}

impl Default for HardwareKey {
    fn default() -> Self {
        Self::new()
    }
}

/// A key made from a password, works on every computer.
#[derive(Clone)]
pub struct PasswordKey {
    key: Key,
    /// For files from before Unicode passwords were supported.
    legacy: Option<Key>,
}

impl PasswordKey {
    pub fn new(password: &str, salt: &str) -> Result<Self, String> {
        Ok(Self::from_salt_bytes(password, &decode_salt(salt)?))
    }

    pub fn from_salt_bytes(password: &str, salt: &[u8]) -> Self {
        let key = derive(password.as_bytes(), salt);
        let latin: Option<Vec<u8>> = password.chars().map(|c| u8::try_from(u32::from(c)).ok()).collect();
        let legacy = latin.map(|latin| {
            if latin == password.as_bytes() { key } else { derive(&latin, salt) }
        });
        Self { key, legacy }
    }

    pub fn seal(&self, data: &Value) -> Value {
        let mut package = Map::from_iter([("password_encoding".to_owned(), json!("utf-8"))]);
        package.extend(seal(&self.key, data));
        Value::Object(package)
    }

    pub fn open(&self, package: &Value) -> Result<Value, DecryptError> {
        let sealed = unpack(package)?;
        let key = match package.get("password_encoding") {
            None | Some(Value::Null) => self.legacy,
            Some(encoding) if encoding == "utf-8" => Some(self.key),
            Some(_) => None,
        };
        key.and_then(|key| open(&key, &sealed)).ok_or(DecryptError::Password)
    }
}

/// Python skips every character that is not base64.
fn decode_salt(salt: &str) -> Result<Vec<u8>, String> {
    let clean: String =
        salt.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')).collect();
    BASE64.decode(clean).map_err(|error| error.to_string())
}

#[derive(Clone)]
pub enum Encryptor {
    Hardware(HardwareKey),
    Password(PasswordKey),
}

impl Encryptor {
    pub fn seal(&self, data: &Value) -> Value {
        match self {
            Self::Hardware(hardware) => Value::Object(seal(&hardware.key, data)),
            Self::Password(password) => password.seal(data),
        }
    }

    pub fn open(&self, package: &Value) -> Result<Value, DecryptError> {
        match self {
            Self::Hardware(hardware) => hardware.open(package),
            Self::Password(password) => password.open(package),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    None,
    Hardware,
    Password,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Hardware => "hardware",
            Self::Password => "password",
        }
    }
}

/// `encryption_config.json`
pub struct EncryptionConfig {
    path: PathBuf,
    values: Mutex<Map<String, Value>>,
    /// The file is there, but could not be read. It can contain the only salt, so it is never overwritten.
    unreadable: bool,
}

impl EncryptionConfig {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("encryption_config.json");
        let mut unreadable = false;
        let mut values = match atomic::read(&path) {
            Ok(Some(bytes)) => match serde_json::from_slice(&bytes) {
                Ok(Value::Object(values)) => values,
                _ => {
                    // It may still contain the salt.
                    atomic::quarantine(&path);
                    Map::new()
                }
            },
            Ok(None) => Map::new(),
            Err(error) => {
                say!("[ERROR] The encryption settings could not be read: {error}");
                unreadable = true;
                Map::new()
            }
        };
        values.shift_remove("password_hash");
        Self { path, values: Mutex::new(values), unreadable }
    }

    fn values(&self) -> std::sync::MutexGuard<'_, Map<String, Value>> {
        self.values.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn snapshot(&self) -> Map<String, Value> {
        self.values().clone()
    }

    /// Saves other values. When that fails the ones before stay, here and in the file, which has the only salt.
    pub fn replace(&self, values: Map<String, Value>) -> io::Result<()> {
        let mut current = self.values();
        if *current != values {
            if self.unreadable {
                let text = "the encryption settings could not be read when the program started, start the program again";
                return Err(io::Error::other(text));
            }
            atomic::write_json(&self.path, &Value::Object(values.clone()), ".encryption.", true)?;
            *current = values;
        }
        Ok(())
    }

    pub fn is_setup_complete(&self) -> bool {
        let values = self.values();
        values.get("setup_completed").is_some_and(text::truthy)
            || values.contains_key("encryption_method")
            || values.contains_key("encryption_enabled")
    }

    pub fn method(&self) -> Method {
        let values = self.values();
        if !values.get("encryption_enabled").is_some_and(text::truthy) {
            return Method::None;
        }
        match values.get("encryption_method").and_then(Value::as_str) {
            Some("hardware") => Method::Hardware,
            Some("password") => Method::Password,
            _ => Method::None,
        }
    }

    pub fn salt(&self) -> Option<String> {
        self.values().get("salt").and_then(Value::as_str).filter(|salt| !salt.is_empty()).map(str::to_owned)
    }

    pub fn set(&self, method: Method, salt: Option<&str>) -> io::Result<()> {
        let mut values = self.snapshot();
        values.insert("encryption_enabled".into(), (method != Method::None).into());
        let name = if method == Method::None { Value::Null } else { method.name().into() };
        values.insert("encryption_method".into(), name);
        values.insert("setup_completed".into(), true.into());
        values.shift_remove("salt");
        if let Some(salt) = salt {
            values.insert("salt".into(), salt.into());
        }
        self.replace(values)
    }
}

/// 64 hexadecimal digits, which the key derivation reads as base64 like the original.
pub fn new_salt() -> String {
    random_bytes::<32>().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Random salt in regular base64.
pub fn new_salt_base64() -> String {
    BASE64.encode(random_bytes::<32>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by the Python version with the password "pässwörd" and the salt below.
    const SALT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn password_round_trip() {
        let key = PasswordKey::new("pässwörd", SALT).unwrap();
        let data = json!({"accounts": {"Ünal": {"cookie": "x"}}});
        let sealed = key.seal(&data);
        assert_eq!(sealed["password_encoding"], "utf-8");
        assert_eq!(key.open(&sealed), Ok(data));
        let wrong = PasswordKey::new("passwort", SALT).unwrap();
        assert_eq!(wrong.open(&sealed), Err(DecryptError::Password));
    }

    #[test]
    fn older_password_files_use_the_latin_key() {
        let key = PasswordKey::new("ñ", SALT).unwrap();
        let old = Value::Object(seal(&derive(&[0xF1], &decode_salt(SALT).unwrap()), &json!({"a": 1})));
        assert_eq!(key.open(&old), Ok(json!({"a": 1})));
        assert!(PasswordKey::new("日", SALT).unwrap().open(&old).is_err());
    }

    #[test]
    fn damaged_packages_are_told_apart_from_wrong_keys() {
        let key = PasswordKey::new("x", SALT).unwrap();
        for broken in [json!([]), json!({"nonce": "AA=="}), json!({"nonce": "?", "tag": "", "ciphertext": ""})] {
            assert!(matches!(key.open(&broken), Err(DecryptError::Malformed(_))), "{broken}");
        }
        let mut sealed = key.seal(&json!({"a": 1}));
        sealed["tag"] = json!(BASE64.encode([0u8; 16]));
        assert_eq!(key.open(&sealed), Err(DecryptError::Password));
    }

    #[test]
    fn hardware_key_opens_files_of_older_versions() {
        let key = HardwareKey::from_identifiers(vec!["uuid".into(), "processor".into(), "board".into()]);
        let old = derive(machine_id(&[machine::host_name(), machine::architecture()]).as_bytes(), HARDWARE_SALT);
        let sealed = Value::Object(seal(&old, &json!({"a": 1})));
        assert_eq!(key.open(&sealed), Ok(json!({"a": 1})));
        // Made when Windows only told the first two values.
        let partial = ["uuid".into(), "processor".into(), machine::host_name(), machine::architecture()];
        let partial = derive(machine_id(&partial).as_bytes(), HARDWARE_SALT);
        let sealed = Value::Object(seal(&partial, &json!({"a": 2})));
        assert_eq!(key.open(&sealed), Ok(json!({"a": 2})));
        let other = Value::Object(seal(&derive(b"other", HARDWARE_SALT), &json!({"a": 1})));
        assert_eq!(key.open(&other), Err(DecryptError::Hardware));
    }

    #[test]
    fn config_remembers_the_method() {
        let folder = tempfile::tempdir().unwrap();
        let config = EncryptionConfig::load(folder.path());
        assert!(!config.is_setup_complete());
        config.set(Method::Password, Some("abc")).unwrap();
        let config = EncryptionConfig::load(folder.path());
        assert_eq!((config.method(), config.salt()), (Method::Password, Some("abc".into())));
        config.set(Method::None, None).unwrap();
        let config = EncryptionConfig::load(folder.path());
        assert_eq!((config.method(), config.salt()), (Method::None, None));
        assert!(config.is_setup_complete());
    }

    #[test]
    fn settings_that_cannot_be_read_are_not_overwritten() {
        let folder = tempfile::tempdir().unwrap();
        // A folder with this name is there and cannot be read on every system.
        std::fs::create_dir(folder.path().join("encryption_config.json")).unwrap();
        let config = EncryptionConfig::load(folder.path());
        let error = config.set(Method::None, None).unwrap_err();
        assert!(error.to_string().contains("start the program again"));
        assert!(!config.is_setup_complete());
    }

    #[test]
    fn old_password_hash_is_dropped() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("encryption_config.json"),
            r#"{"encryption_enabled": true, "encryption_method": "password", "password_hash": "x"}"#,
        )
        .unwrap();
        assert!(!EncryptionConfig::load(folder.path()).snapshot().contains_key("password_hash"));
    }
}
