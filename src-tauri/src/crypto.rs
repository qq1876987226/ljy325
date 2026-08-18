use std::fs;
use std::path::Path;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use rand::RngCore;

/// 首次运行生成 32 字节随机密钥并落盘；之后从磁盘读取。
pub fn load_or_create_key(dir: &Path) -> Result<[u8; 32], String> {
    let key_path = dir.join("key.bin");
    if key_path.exists() {
        let bytes = fs::read(&key_path).map_err(|e| format!("读取密钥失败: {e}"))?;
        if bytes.len() != 32 {
            return Err("key.bin 已损坏（长度不是 32 字节）。请备份 novel.db 后再处理密钥文件。".into());
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&bytes);
        Ok(key)
    } else {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        fs::write(&key_path, key).map_err(|e| format!("写入密钥失败: {e}"))?;
        Ok(key)
    }
}

/// AES-256-GCM 加密，输出 base64(nonce || ciphertext)。
pub fn encrypt(key: &[u8; 32], plaintext: &str) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ct = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| "加密失败".to_string())?;
    let mut out = nonce_bytes.to_vec();
    out.extend_from_slice(&ct);
    Ok(B64.encode(out))
}

/// 解密 base64(nonce || ciphertext)。对空/无效数据容错，返回空字符串而非 panic。
pub fn decrypt(key: &[u8; 32], encoded: &str) -> String {
    if encoded.is_empty() {
        return String::new();
    }
    let cipher = match Aes256Gcm::new_from_slice(key) {
        Ok(c) => c,
        Err(_) => return String::new(),
    };
    let data = match B64.decode(encoded) {
        Ok(d) => d,
        Err(_) => return String::new(),
    };
    if data.len() < 12 {
        return String::new();
    }
    let (nonce_bytes, ct) = data.split_at(12);
    let nonce = Nonce::from_slice(nonce_bytes);
    match cipher.decrypt(nonce, ct) {
        Ok(pt) => String::from_utf8(pt).unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// 不计空白字符（含全角空格）的字数，与前端 countChars 对齐。
pub fn count_words(text: &str) -> i64 {
    text.chars().filter(|c| !c.is_whitespace()).count() as i64
}

/// 导出标题：已带「第…章」则不再重复加前缀。
pub fn export_heading(idx: usize, title: &str) -> String {
    let t = title.trim();
    if chapter_title_has_prefix(t) {
        t.to_string()
    } else if t.is_empty() {
        format!("第{idx}章")
    } else {
        format!("第{idx}章 {t}")
    }
}

fn chapter_title_has_prefix(title: &str) -> bool {
    let mut chars = title.chars();
    if chars.next() != Some('第') {
        return false;
    }
    title.contains('章')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt() {
        let mut key = [0u8; 32];
        key[0] = 7;
        let enc = encrypt(&key, "你好，世界").unwrap();
        assert_eq!(decrypt(&key, &enc), "你好，世界");
        assert_eq!(decrypt(&key, ""), "");
        assert_eq!(decrypt(&key, "???"), "");
    }

    #[test]
    fn word_count_skips_whitespace() {
        assert_eq!(count_words("你好 世界"), 4);
        assert_eq!(count_words("你好\u{3000}\u{3000}世界"), 4);
        assert_eq!(count_words("  \n\t"), 0);
    }

    #[test]
    fn export_heading_avoids_duplicate_prefix() {
        assert_eq!(export_heading(1, "第一章 相遇"), "第一章 相遇");
        assert_eq!(export_heading(1, "相遇"), "第1章 相遇");
        assert_eq!(export_heading(2, "  "), "第2章");
    }
}
