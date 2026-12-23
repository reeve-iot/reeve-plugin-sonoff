use aes::Aes128;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use base64::{Engine, engine::general_purpose::STANDARD};
use md5::{Digest, Md5};
use serde_json::Value;

use crate::{Error, Fields};

pub(crate) struct Sealed {
    pub data: String,
    pub iv: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Body {
    Plain(Value),
    Encrypted { data: String, iv: String },
}

impl Body {
    pub fn open(&self, key: Option<&str>) -> Result<Fields, Error> {
        match (self, key) {
            (Body::Plain(Value::Object(fields)), None) => Ok(fields.clone()),
            (Body::Plain(Value::String(text)), None) => first_object(text.as_bytes()).ok_or(Error::Unreadable),
            (Body::Plain(_), None) => Err(Error::Unreadable),
            (Body::Plain(_), Some(_)) => Err(Error::NotEncrypted),
            (Body::Encrypted { .. }, None) => Err(Error::KeyMissing),
            (Body::Encrypted { data, iv }, Some(key)) => {
                let text = decrypt(data, iv, key).ok_or(Error::KeyWrong)?;
                first_object(&text).ok_or(Error::KeyWrong)
            }
        }
    }
}

pub(crate) fn seal(fields: &Fields, key: &str) -> Sealed {
    let mut iv = [0u8; 16];
    getrandom::fill(&mut iv).expect("the operating system provides random bytes");
    let text = serde_json::to_vec(fields).expect("a JSON object can be written");
    let data = cbc::Encryptor::<Aes128>::new(&Md5::digest(key), &iv.into()).encrypt_padded_vec::<Pkcs7>(&text);
    Sealed { data: STANDARD.encode(data), iv: STANDARD.encode(iv) }
}

fn decrypt(data: &str, iv: &str, key: &str) -> Option<Vec<u8>> {
    let iv = STANDARD.decode(iv).ok()?;
    cbc::Decryptor::<Aes128>::new_from_slices(&Md5::digest(key), &iv)
        .ok()?
        .decrypt_padded_vec::<Pkcs7>(&STANDARD.decode(data).ok()?)
        .ok()
}

fn first_object(text: &[u8]) -> Option<Fields> {
    serde_json::Deserializer::from_slice(text).into_iter().next()?.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const KEY: &str = "f0e1d2c3-aaaa-bbbb-cccc-0123456789ab";

    #[test]
    fn opens_a_message_that_openssl_encrypted() {
        let body = Body::Encrypted {
            data: "H+OMB2SjaesgplTF/wN7w7LEKVxACbJVUJtAq8IIBfA=".into(),
            iv: "AAECAwQFBgcICQoLDA0ODw==".into(),
        };
        assert_eq!(Value::Object(body.open(Some(KEY)).unwrap()), json!({"switch": "on", "power": "12.50"}));
    }

    #[test]
    fn reads_the_first_object_when_the_firmware_pads_twice() {
        let body = Body::Encrypted {
            data: "i5RgECPQLQlvERsNgsTzqLaRvIaswBYuGoqi+CTl72M=".into(),
            iv: "AAECAwQFBgcICQoLDA0ODw==".into(),
        };
        assert_eq!(Value::Object(body.open(Some(KEY)).unwrap()), json!({"switch": "on"}));
    }

    #[test]
    fn names_a_wrong_missing_or_unneeded_key() {
        let sealed = seal(json!({"switch": "on"}).as_object().unwrap(), KEY);
        let encrypted = Body::Encrypted { data: sealed.data, iv: sealed.iv };
        assert_eq!(encrypted.open(Some("another key")), Err(Error::KeyWrong));
        assert_eq!(encrypted.open(None), Err(Error::KeyMissing));
        assert_eq!(Body::Plain(json!({"switch": "on"})).open(Some(KEY)), Err(Error::NotEncrypted));
    }
}
