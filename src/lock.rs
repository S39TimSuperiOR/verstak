//! Пароль Верстака для флешки: без него нельзя выгрузить проекты через Верстак.
//! В настройках хранится только хэш PBKDF2-HMAC-SHA256 со случайной солью, сам пароль — нигде.

use sha2::Sha256;

const ROUNDS: u32 = 200_000;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

fn derive(pass: &str, salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<Sha256>(pass.as_bytes(), salt, rounds, &mut out);
    out
}

/// Строка для настроек: "pbkdf2-sha256$раунды$соль$хэш"
pub fn make(pass: &str) -> Result<String, String> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| format!("Нет случайных чисел: {e}"))?;
    Ok(format!("pbkdf2-sha256${ROUNDS}${}${}", hex(&salt), hex(&derive(pass, &salt, ROUNDS))))
}

/// Подходит ли пароль к сохранённой строке. Испорченная строка — не подходит ничто.
pub fn check(stored: &str, pass: &str) -> bool {
    let parts: Vec<&str> = stored.split('$').collect();
    let [kind, rounds, salt, hash] = parts[..] else { return false };
    let (Ok(rounds), Some(salt), Some(hash)) = (rounds.parse::<u32>(), unhex(salt), unhex(hash)) else { return false };
    if kind != "pbkdf2-sha256" || rounds == 0 || hash.len() != 32 {
        return false;
    }
    let got = derive(pass, &salt, rounds);
    // сравнение без раннего выхода
    got.iter().zip(&hash).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip() {
        let s = super::make("секрет-123").unwrap();
        assert!(s.starts_with("pbkdf2-sha256$200000$"));
        assert!(super::check(&s, "секрет-123"));
        assert!(!super::check(&s, "секрет-124"));
        assert!(!super::check("мусор", "x"));
        assert!(!super::check("", ""));
        assert_ne!(s, super::make("секрет-123").unwrap(), "соль каждый раз новая");
    }
}
