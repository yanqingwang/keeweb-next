//! macOS Touch ID / Face ID quick unlock for KDBX master passwords.
//!
//! The app never changes the KDBX format. On unlock we ask the system to
//! release a symmetric key, decrypt the per-file master password, then the
//! normal `kdbxweb.Credentials` path runs with it.
//!
//! The release build is ad-hoc signed. macOS rejects every Data Protection
//! Keychain request from such a build with `errSecMissingEntitlement`
//! (-34018), and Secure Enclave keys are only supported in that keychain. The
//! AES key therefore lives in the login keychain, while LocalAuthentication
//! gates the quick-unlock action: without a successful Touch ID / Face ID
//! check Rust never calls the decrypt path. This is weaker than a
//! Secure-Enclave-backed key: the login-keychain item has no per-item ACL on
//! this build, so a process running as the same user could read it. The
//! biometric check is an app-level gate, not hardware-enforced isolation.

use aes_gcm::{
    aead::{Aead, AeadCore, KeyInit, OsRng},
    Aes256Gcm, Nonce,
};
use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LABiometryType, LAContext, LAError, LAPolicy};
use security_framework::passwords::PasswordOptions;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use tauri::command;

const SERVICE: &str = "info.keeweb.next.touchid";
const ACCOUNT: &str = "encryption-key";
const WRAPPED_PREFIX: &[u8] = b"KEEWEB-NEXT-V1";

static KEY_CACHE: OnceLock<Mutex<Option<Vec<u8>>>> = OnceLock::new();

#[derive(serde::Deserialize)]
pub struct ProtectedValueData {
    pub data: Vec<u8>,
    pub salt: Vec<u8>,
}

#[derive(serde::Serialize)]
pub struct WrappedValue {
    pub data: Vec<u8>,
    pub salt: Vec<u8>,
}

#[derive(serde::Serialize)]
pub struct HardwareStatus {
    pub available: bool,
    pub biometry_type: String,
    pub error: Option<String>,
}

fn key_cache() -> &'static Mutex<Option<Vec<u8>>> {
    KEY_CACHE.get_or_init(|| Mutex::new(None))
}

fn keychain_error_message(err: security_framework::base::Error) -> String {
    match err.code() {
        // errSecUserCanceled / errSecAuthFailed
        -128 => "User refused biometric authentication".to_string(),
        -25293 => "SecKeyCreateDecryptedData: keychain authentication failed".to_string(),
        -34018 => {
            "Touch ID quick unlock is unavailable: this app build is missing the Keychain entitlement"
                .to_string()
        }
        _ => format!("Keychain error: {err}"),
    }
}

/// Load the app-wide AES key from the keychain, creating it on first use.
///
/// The key is cached for the process lifetime so `hardwareEncrypt` normally
/// does not ask for authentication after the first unlock. The cache is
/// cleared when Touch ID is disabled.
fn load_or_create_key() -> Result<Vec<u8>, String> {
    if let Some(key) = key_cache().lock().expect("key cache").clone() {
        return Ok(key);
    }

    match security_framework::passwords::generic_password(keychain_query_options()) {
        Ok(key) if key.len() == 32 => {
            *key_cache().lock().expect("key cache") = Some(key.clone());
            Ok(key)
        }
        Ok(_) => {
            // A stale or truncated item: replace it rather than deriving a
            // key from malformed bytes.
            remove_stored_key();
            create_key()
        }
        Err(err) if err.code() == -25300 => create_key(),
        Err(err) => Err(keychain_error_message(err)),
    }
}

fn create_key() -> Result<Vec<u8>, String> {
    let mut key = vec![0u8; 32];
    getrandom02::getrandom(&mut key).map_err(|e| format!("random key failed: {e}"))?;
    security_framework::passwords::set_generic_password_options(&key, keychain_store_options())
        .map_err(keychain_error_message)?;
    *key_cache().lock().expect("key cache") = Some(key.clone());
    Ok(key)
}

fn keychain_query_options() -> PasswordOptions {
    let mut options = PasswordOptions::new_generic_password(SERVICE, ACCOUNT);
    options.set_access_synchronized(Some(false));
    options
}

fn keychain_store_options() -> PasswordOptions {
    let mut options = keychain_query_options();
    options.set_label("KeeWeb Next Touch ID quick unlock");
    options
}

fn remove_stored_key() {
    *key_cache().lock().expect("key cache") = None;
    let _ =
        security_framework::passwords::delete_generic_password_options(keychain_query_options());
}

/// Convert the xor-encoded `ProtectedValue` pair from JS into plaintext bytes.
fn read_protected(value: &ProtectedValueData) -> Result<Vec<u8>, String> {
    if value.data.len() != value.salt.len() {
        return Err("invalid protected value".to_string());
    }
    Ok(value
        .data
        .iter()
        .zip(value.salt.iter())
        .map(|(d, s)| d ^ s)
        .collect())
}

/// Wrap plaintext in a fresh random salt so it can cross IPC as a
/// `ProtectedValue` without ever putting the plaintext bytes in a JS string.
fn make_protected(plain: &[u8]) -> WrappedValue {
    let mut salt = vec![0u8; plain.len()];
    let _ = getrandom02::getrandom(&mut salt);
    let data: Vec<u8> = plain.iter().zip(salt.iter()).map(|(p, s)| p ^ s).collect();
    WrappedValue { data, salt }
}

fn la_error_message(code: isize, description: &str) -> String {
    // open-view.js recognises "User refused" as a cancellation. Surface the
    // typed LAError so a cancelled prompt is not shown as a vault error.
    match LAError(code) {
        LAError::UserCancel | LAError::AppCancel | LAError::SystemCancel => {
            "User refused biometric authentication".to_string()
        }
        LAError::BiometryNotAvailable
        | LAError::BiometryNotEnrolled
        | LAError::BiometryLockout
        | LAError::PasscodeNotSet => "Touch ID is unavailable; use the master password".to_string(),
        _ => format!("LocalAuthentication error: {description}"),
    }
}

fn authenticate(reason: &str) -> Result<(), String> {
    let context = unsafe { LAContext::new() };
    let fallback_title = NSString::from_str("Use Password");
    let cancel_title = NSString::from_str("Cancel");
    let localized_reason = NSString::from_str(reason);
    unsafe {
        context.setLocalizedFallbackTitle(Some(&fallback_title));
        context.setLocalizedCancelTitle(Some(&cancel_title));
        context.setLocalizedReason(&localized_reason);
        // A successful lock-screen unlock must not silently satisfy this
        // prompt: the user asked to unlock the vault now.
        context.setTouchIDAuthenticationAllowableReuseDuration(0.0);
    }
    let policy = if unsafe {
        context
            .canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthenticationWithBiometrics)
            .is_ok()
    } {
        LAPolicy::DeviceOwnerAuthenticationWithBiometrics
    } else {
        LAPolicy::DeviceOwnerAuthentication
    };

    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    let block = RcBlock::new(move |success: Bool, error: *mut NSError| {
        if success.as_bool() {
            tx.send(Ok(())).ok();
            return;
        }
        let message = if error.is_null() {
            "Touch ID authentication failed".to_string()
        } else {
            // SAFETY: LocalAuthentication passes a valid NSError for the
            // duration of the reply block.
            let error = unsafe { &*error };
            la_error_message(error.code(), &error.localizedDescription().to_string())
        };
        tx.send(Err(message)).ok();
    });
    unsafe {
        context.evaluatePolicy_localizedReason_reply(policy, &localized_reason, &block);
    }

    match rx.recv() {
        Ok(Ok(())) => Ok(()),
        Ok(Err(message)) => Err(message),
        Err(_) => Err("LocalAuthentication did not respond".to_string()),
    }
}

async fn authenticate_on_blocking_thread(reason: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || authenticate(&reason))
        .await
        .map_err(|e| format!("Touch ID prompt failed: {e}"))?
}

#[command]
pub fn hardware_crypto_status() -> HardwareStatus {
    let context = unsafe { LAContext::new() };
    let biometry_type = match unsafe { context.biometryType() } {
        LABiometryType::TouchID => "touchId",
        LABiometryType::FaceID => "faceId",
        LABiometryType::OpticID => "opticId",
        LABiometryType::None => "none",
        other => {
            return HardwareStatus {
                available: false,
                biometry_type: format!("unknown-{}", other.0),
                error: Some("unrecognised biometric hardware".to_string()),
            }
        }
    };
    let available = unsafe {
        context
            .canEvaluatePolicy_error(LAPolicy::DeviceOwnerAuthentication)
            .is_ok()
    };
    HardwareStatus {
        available,
        biometry_type: biometry_type.to_string(),
        error: if available {
            None
        } else {
            Some("no Touch ID, Face ID or login password is configured".to_string())
        },
    }
}

#[command]
pub async fn hardware_authenticate(prompt: Option<String>) -> Result<(), String> {
    let reason = prompt.unwrap_or_else(|| "verify your identity".to_string());
    authenticate_on_blocking_thread(reason).await
}

#[command]
pub async fn hardware_encrypt(mut value: ProtectedValueData) -> Result<WrappedValue, String> {
    let mut password = read_protected(&value)?;
    value.data.fill(0);
    value.salt.fill(0);
    let key = load_or_create_key()?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let mut sealed = WRAPPED_PREFIX.to_vec();
    sealed.extend_from_slice(nonce.as_slice());
    let ciphertext = cipher
        .encrypt(&nonce, password.as_ref())
        .map_err(|_| "failed to encrypt the master password".to_string())?;
    sealed.extend_from_slice(&ciphertext);
    password.fill(0);
    Ok(make_protected(&sealed))
}

#[command]
pub async fn hardware_decrypt(
    value: ProtectedValueData,
    touch_id_prompt: Option<String>,
) -> Result<WrappedValue, String> {
    let reason = touch_id_prompt.unwrap_or_else(|| "unlock your database".to_string());
    authenticate_on_blocking_thread(reason).await?;
    let key = load_or_create_key()?;
    let mut sealed = read_protected(&value)?;
    if sealed.len() < WRAPPED_PREFIX.len() + 12 + 16 || !sealed.starts_with(WRAPPED_PREFIX) {
        sealed.fill(0);
        return Err(
            "SecKeyCreateDecryptedData: stored Touch ID data is invalid; please disable and re-enable Touch ID in Settings"
                .to_string(),
        );
    }
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let nonce = Nonce::from_slice(&sealed[WRAPPED_PREFIX.len()..WRAPPED_PREFIX.len() + 12]);
    let mut password = cipher
        .decrypt(nonce, &sealed[WRAPPED_PREFIX.len() + 12..])
        .map_err(|_| {
            "SecKeyCreateDecryptedData: the stored Touch ID key no longer matches; disable and re-enable Touch ID in Settings"
                .to_string()
        })?;
    sealed.fill(0);
    let result = make_protected(&password);
    password.fill(0);
    Ok(result)
}

#[command]
pub fn hardware_crypto_delete_key() -> Result<(), String> {
    remove_stored_key();
    Ok(())
}
