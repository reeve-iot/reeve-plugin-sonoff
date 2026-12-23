use aes::Aes128;
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use base64::{Engine, prelude::BASE64_STANDARD};
use md5::{Digest, Md5};

pub fn encrypt(text: &str, key: &str) -> (String, String) {
    let mut iv = [0u8; 16];
    getrandom::fill(&mut iv).unwrap();
    let sealed =
        cbc::Encryptor::<Aes128>::new(&Md5::digest(key.as_bytes()), &iv.into()).encrypt_padded_vec::<Pkcs7>(text.as_bytes());
    (BASE64_STANDARD.encode(sealed), BASE64_STANDARD.encode(iv))
}

pub fn decrypt(data: &str, iv: &str, key: &str) -> Option<String> {
    let (data, iv) = (BASE64_STANDARD.decode(data).ok()?, BASE64_STANDARD.decode(iv).ok()?);
    let plain =
        cbc::Decryptor::<Aes128>::new_from_slices(&Md5::digest(key.as_bytes()), &iv).ok()?.decrypt_padded_vec::<Pkcs7>(&data);
    String::from_utf8(plain.ok()?).ok()
}
