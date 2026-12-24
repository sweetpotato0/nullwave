//! The two services and encoded account data are shared with the Swift client.
use super::protocol::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use core_foundation::{
    base::TCFType,
    data::CFData,
    dictionary::CFDictionary,
    string::{CFString, CFStringRef},
};
use security_framework::passwords::get_generic_password;
use security_framework_sys::{
    access_control::kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
    base::{errSecDuplicateItem, errSecItemNotFound},
    item::{kSecAttrAccount, kSecAttrService, kSecClass, kSecClassGenericPassword, kSecValueData},
    keychain_item::{SecItemAdd, SecItemUpdate},
};

const SERVICE: &str = "local.nullwave.wechat-clawbot";
const KEY: &str = "default";
const FAILURE: &str = "无法访问钥匙串中的微信连接凭据。";
unsafe extern "C" {
    static kSecAttrAccessible: CFStringRef;
}

pub fn load() -> Outcome<Option<Credentials>> {
    match get_generic_password(SERVICE, KEY) {
        Ok(data) => {
            let account: Credentials = serde_json::from_slice(&data).map_err(|_| FAILURE)?;
            Ok(account.valid().then_some(account))
        }
        Err(e) if e.code() == errSecItemNotFound => Ok(None),
        Err(_) => Err(FAILURE),
    }
}

fn store(service: &str, key: &str, data: &[u8], replace: bool) -> Result<(), i32> {
    // SAFETY: Security.framework constants are static CFStrings. Both dictionaries
    // retain their values through the synchronous calls. No result is requested.
    unsafe {
        let string = |s| CFString::wrap_under_get_rule(s);
        let mut query = vec![
            (
                string(kSecClass),
                string(kSecClassGenericPassword).as_CFType(),
            ),
            (string(kSecAttrService), CFString::new(service).as_CFType()),
            (string(kSecAttrAccount), CFString::new(key).as_CFType()),
        ];
        let value = (string(kSecValueData), CFData::from_buffer(data).as_CFType());
        if replace {
            let selector = CFDictionary::from_CFType_pairs(&query);
            let update = CFDictionary::from_CFType_pairs(std::slice::from_ref(&value));
            match SecItemUpdate(selector.as_concrete_TypeRef(), update.as_concrete_TypeRef()) {
                0 => return Ok(()),
                code if code == errSecItemNotFound => {}
                other => return Err(other),
            }
        }
        query.push(value);
        query.push((
            string(kSecAttrAccessible),
            string(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly).as_CFType(),
        ));
        let new_item = CFDictionary::from_CFType_pairs(&query);
        match SecItemAdd(new_item.as_concrete_TypeRef(), std::ptr::null_mut()) {
            0 => Ok(()),
            other => Err(other),
        }
    }
}

pub fn save(account: &Credentials) -> Outcome<()> {
    store(
        SERVICE,
        KEY,
        &serde_json::to_vec(account).map_err(|_| FAILURE)?,
        true,
    )
    .map_err(|_| FAILURE)
}

pub fn approval_secret() -> Outcome<Vec<u8>> {
    const SERVICE: &str = "local.nullwave.collaboration";
    const KEY: &str = "webhook-secret";
    const ERROR: &str = "无法访问协作室授权密钥。";
    let bytes = match get_generic_password(SERVICE, KEY) {
        Ok(v) => v,
        Err(e) if e.code() == errSecItemNotFound => {
            let mut random = [0; 48];
            security_framework::random::SecRandom::default()
                .copy_bytes(&mut random)
                .map_err(|_| ERROR)?;
            let value = STANDARD.encode(random).into_bytes();
            match store(SERVICE, KEY, &value, false) {
                Ok(()) => value,
                Err(e) if e == errSecDuplicateItem => {
                    get_generic_password(SERVICE, KEY).map_err(|_| ERROR)?
                }
                _ => return Err(ERROR),
            }
        }
        Err(_) => return Err(ERROR),
    };
    if !(32..=4096).contains(&bytes.len()) {
        return Err(ERROR);
    }
    Ok(bytes)
}
