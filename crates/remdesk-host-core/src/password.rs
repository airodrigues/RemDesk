//! Regras e resumo da senha do RemDesk.
//!
//! A senha nunca é guardada: guarda-se só o resumo Argon2id, no formato de texto PHC
//! (`$argon2id$v=19$...`), com sal aleatório e os parâmetros padrão da biblioteca.
//! Sem resumo, ou com um resumo ilegível, ninguém entra: nunca vira "sem senha = entra".

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{Error as HashError, PasswordHasher, PasswordVerifier};
use argon2::Argon2;

/// Mínimo de caracteres (letras, não bytes) de uma senha nova.
pub const MIN_PASSWORD_CHARS: usize = 10;
/// Acima disso a senha é recusada antes de qualquer cálculo, para um pedido gigante
/// não custar tempo de processador.
pub const MAX_PASSWORD_BYTES: usize = 1024;

#[derive(Debug, PartialEq)]
pub enum PasswordError {
    TooShort,
    TooLong,
    HashFailed,
}

/// Resumo de uma senha nova, pronto para gravar.
pub fn hash_password(plain: &str) -> Result<String, PasswordError> {
    if plain.len() > MAX_PASSWORD_BYTES {
        return Err(PasswordError::TooLong);
    }
    if plain.chars().count() < MIN_PASSWORD_CHARS {
        return Err(PasswordError::TooShort);
    }
    Argon2::default()
        .hash_password(plain.as_bytes())
        .map(|h| h.to_string())
        .map_err(|_| PasswordError::HashFailed)
}

#[derive(Debug, PartialEq)]
pub enum Verify {
    /// A senha confere.
    Ok,
    /// A senha não confere (ou é grande demais para ser conferida).
    Wrong,
    /// Nenhuma senha foi definida neste desktop.
    NotSet,
    /// O resumo guardado não pode ser lido.
    Corrupt,
}

/// Confere uma senha contra o resumo guardado (`None` = nenhum resumo guardado).
pub fn verify_password(stored: Option<&str>, plain: &str) -> Verify {
    let Some(stored) = stored else {
        return Verify::NotSet;
    };
    let Ok(parsed) = PasswordHash::new(stored) else {
        return Verify::Corrupt;
    };
    if plain.len() > MAX_PASSWORD_BYTES {
        return Verify::Wrong;
    }
    match Argon2::default().verify_password(plain.as_bytes(), &parsed) {
        Ok(()) => Verify::Ok,
        Err(HashError::PasswordInvalid) => Verify::Wrong,
        Err(_) => Verify::Corrupt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimo_de_10_contado_em_letras_nao_em_bytes() {
        assert_eq!(hash_password("123456789"), Err(PasswordError::TooShort));
        assert_eq!(hash_password("açãoçãoçã"), Err(PasswordError::TooShort)); // 9 letras, 15 bytes
        assert!(hash_password("açãoçãoçãé").is_ok()); // 10 letras
    }

    #[test]
    fn confere_certa_e_errada() {
        let h = hash_password("correta cavalo 1").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert_eq!(verify_password(Some(&h), "correta cavalo 1"), Verify::Ok);
        assert_eq!(verify_password(Some(&h), "correta cavalo 2"), Verify::Wrong);
    }

    #[test]
    fn sem_senha_ou_com_arquivo_estragado_nunca_abre() {
        assert_eq!(verify_password(None, "qualquer coisa"), Verify::NotSet);
        assert_eq!(verify_password(Some(""), ""), Verify::Corrupt);
        assert_eq!(verify_password(Some("lixo"), "lixo"), Verify::Corrupt);
    }

    #[test]
    fn senha_gigante_e_recusada_sem_calcular() {
        let h = hash_password("correta cavalo 1").unwrap();
        assert_eq!(
            hash_password(&"a".repeat(MAX_PASSWORD_BYTES + 1)),
            Err(PasswordError::TooLong)
        );
        assert_eq!(
            verify_password(Some(&h), &"a".repeat(MAX_PASSWORD_BYTES + 1)),
            Verify::Wrong
        );
    }
}
