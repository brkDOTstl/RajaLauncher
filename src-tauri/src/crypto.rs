use aes::cipher::{generic_array::GenericArray, BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes128;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

/// Beatoraja's hardcoded AES-128 key from `bms.player.beatoraja.IRConfig` -> `CipherUtils`.
const BEATORAJA_AES_KEY: &[u8; 16] = b"0123456789abcdef";

/// Encrypts a plaintext string identically to Java's `Cipher.getInstance("AES")` (AES/ECB/PKCS5Padding) + Base64.
pub fn encrypt_ir_secret(plaintext: &str) -> Result<String, String> {
    if plaintext.is_empty() {
        return Ok(String::new());
    }
    let cipher = Aes128::new(GenericArray::from_slice(BEATORAJA_AES_KEY));
    let mut data = plaintext.as_bytes().to_vec();
    let pad_len = 16 - (data.len() % 16);
    data.extend(std::iter::repeat(pad_len as u8).take(pad_len));

    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(16) {
        let mut block = GenericArray::clone_from_slice(chunk);
        cipher.encrypt_block(&mut block);
        out.extend_from_slice(&block);
    }
    Ok(BASE64.encode(&out))
}

/// Decrypts a Base64-encoded AES-128-ECB-PKCS5Padding string produced by beatoraja's `CipherUtils`.
pub fn decrypt_ir_secret(ciphertext_b64: &str) -> Result<String, String> {
    if ciphertext_b64.is_empty() {
        return Ok(String::new());
    }
    let encrypted = BASE64
        .decode(ciphertext_b64.trim())
        .map_err(|e| format!("Invalid Base64: {}", e))?;
    if encrypted.is_empty() || encrypted.len() % 16 != 0 {
        return Err("Invalid AES block length".to_string());
    }
    let cipher = Aes128::new(GenericArray::from_slice(BEATORAJA_AES_KEY));
    let mut out = Vec::with_capacity(encrypted.len());
    for chunk in encrypted.chunks(16) {
        let mut block = GenericArray::clone_from_slice(chunk);
        cipher.decrypt_block(&mut block);
        out.extend_from_slice(&block);
    }
    let pad_len = *out.last().ok_or("Empty decrypted payload")? as usize;
    if pad_len == 0 || pad_len > 16 || pad_len > out.len() {
        return Err("Invalid PKCS5/PKCS7 padding".to_string());
    }
    if !out[out.len() - pad_len..].iter().all(|&b| b as usize == pad_len) {
        return Err("Corrupt PKCS5/PKCS7 padding bytes".to_string());
    }
    out.truncate(out.len() - pad_len);
    String::from_utf8(out).map_err(|e| format!("Invalid UTF-8 after decrypt: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_aes_ecb() {
        for sample in ["", "a", "Player1", "my_super_secret_password_123456!"] {
            let enc = encrypt_ir_secret(sample).unwrap();
            let dec = decrypt_ir_secret(&enc).unwrap();
            assert_eq!(dec, sample);
        }
    }
}
