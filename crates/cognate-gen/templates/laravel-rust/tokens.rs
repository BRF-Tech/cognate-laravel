//! Laravel Sanctum's personal access tokens: what `createToken()` stores, `auth:sanctum` accepts and
//! `currentAccessToken()->delete()` ends. The rows are the PHP app's: either app takes the tokens
//! the other one issued. Sanctum's defaults: every ability, no expiry but the row's own.

use laravel::http::Request;
use laravel::model::model;
use sha2::Digest as _;

use crate::clock::{self, DbTime};
use crate::models::PhpUser;

/// `Laravel\Sanctum\PersonalAccessToken`.
#[model(table = "personal_access_tokens")]
pub struct PersonalAccessToken {
    pub id: i64,
    pub tokenable_type: String,
    pub tokenable_id: i64,
    pub name: String,
    pub token: String,
    pub abilities: Option<String>,
    pub last_used_at: Option<DbTime>,
    pub expires_at: Option<DbTime>,
    pub r#created_at: Option<DbTime>,
    pub r#updated_at: Option<DbTime>,
}

/// What `tokenable_type` holds for the app's user.
const USER: &str = "PHP_MORPH";

/// The `sanctum` guard of a route without a session.
#[laravel::container::singleton]
pub struct Tokens;

impl laravel::auth::RequestGuard for Tokens {
    type User = PhpUser;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<PhpUser>> {
        let Some(row) = find(request).await? else {
            return Ok(None);
        };
        let now = clock::now();
        if row.expires_at.is_some_and(|at| at.at() < now) || row.tokenable_type != USER {
            return Ok(None);
        }
        let user = PhpUser::query()
            .filter(PhpUser::php_key.eq(row.tokenable_id))
            .first()
            .await?;
        if user.is_some() {
            let now = Some(clock::db_time(now));
            PersonalAccessToken::query()
                .filter(PersonalAccessToken::id.eq(row.id))
                .update()
                .last_used_at(now)
                .updated_at(now)
                .await?;
        }
        Ok(user)
    }
}

/// `Request::bearerToken()`: what follows the header's last `Bearer `, up to a comma.
fn bearer(header: &str) -> Option<&str> {
    let at = header.to_ascii_lowercase().rfind("bearer ")?;
    let token = &header[at + "bearer ".len()..];
    Some(token.split_once(',').map_or(token, |(token, _)| token))
}

/// The token's row ID, if it names one, and its text; `None` for one Sanctum doesn't look up.
fn parts(token: &str) -> Option<(Option<&str>, &str)> {
    // PHP's `empty()` takes "0" for nothing.
    let some = |text: &str| !text.is_empty() && text != "0";
    match token.split_once('|') {
        Some((id, text)) => (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && some(text))
            .then_some((Some(id), text)),
        None => some(token).then_some((None, token)),
    }
}

/// `PersonalAccessToken::findToken()` of the request's token.
async fn find(request: &Request) -> laravel::Result<Option<PersonalAccessToken>> {
    let header = request.header("authorization").unwrap_or_default();
    let Some((id, text)) = bearer(header).and_then(parts) else {
        return Ok(None);
    };
    let hash = sha256(text);
    let Some(id) = id else {
        return PersonalAccessToken::query()
            .filter(PersonalAccessToken::token.eq(hash))
            .first()
            .await;
    };
    // The database reads the ID: one past 64 bits is no row on SQLite and PostgreSQL's error.
    let id = crate::php::int_key(id, 64, "eq".to_owned())?;
    let row = PersonalAccessToken::query()
        .filter(PersonalAccessToken::id.eq(id))
        .first()
        .await?;
    Ok(row.filter(|row| equal(&row.token, &hash)))
}

/// `$user->createToken($name)->plainTextToken`.
pub async fn issue(user: &PhpUser, name: String) -> laravel::Result<String> {
    let text = entropy()?;
    let text = format!("{text}{:08x}", crc32b(text.as_bytes()));
    let now = Some(clock::db_time(clock::now()));
    let row = laravel::model::create!(PersonalAccessToken {
        tokenable_type: USER.to_owned(),
        tokenable_id: user.php_key,
        name: name,
        token: sha256(&text),
        abilities: Some("[\"*\"]".to_owned()),
        created_at: now,
        updated_at: now,
        ..
    })
    .await?;
    Ok(format!("{}|{text}", row.id))
}

/// `$request->user()->currentAccessToken()->delete()`: ends the token the request came with.
pub async fn forget(request: &Request) -> laravel::Result<()> {
    if let Some(row) = find(request).await? {
        PersonalAccessToken::query()
            .filter(PersonalAccessToken::id.eq(row.id))
            .delete()
            .await?;
    }
    Ok(())
}

fn sha256(text: &str) -> String {
    hex::encode(sha2::Sha256::digest(text.as_bytes()))
}

/// `hash_equals()`: as long for a hash that differs early as for one that differs late.
fn equal(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

/// `Str::random(40)`: letters and digits, each as likely.
fn entropy() -> laravel::Result<String> {
    const LETTERS: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::with_capacity(40);
    while out.len() < 40 {
        for byte in crate::php::random_bytes::<64>()? {
            // 248 is the last multiple of 62 a byte reaches: the rest would favour some letters.
            if byte < 248 && out.len() < 40 {
                out.push(char::from(LETTERS[usize::from(byte % 62)]));
            }
        }
    }
    Ok(out)
}

/// `hash('crc32b', $text)`.
fn crc32b(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(u32::MAX, |mut crc, byte| {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
        crc
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Laravel's `bearerToken()` and Sanctum's guard take from each header, as PHP answered.
    #[test]
    fn a_header_gives_the_token_php_reads() {
        for (header, want) in [
            ("Bearer 1|abc", Some((Some("1"), "abc"))),
            ("bearer 1|abc", Some((Some("1"), "abc"))),
            ("Bearer 01|abc", Some((Some("01"), "abc"))),
            ("Bearer 1|abc,x", Some((Some("1"), "abc"))),
            ("words Bearer 1|abc", Some((Some("1"), "abc"))),
            ("Bearer Bearer 1|abc", Some((Some("1"), "abc"))),
            ("Bearer abc", Some((None, "abc"))),
            ("Bearer 1|a|b", Some((Some("1"), "a|b"))),
            ("Bearer  1|abc", None),
            ("Bearer +1|abc", None),
            ("Bearer 1.0|abc", None),
            ("Bearer |abc", None),
            ("Bearer 1|", None),
            ("Bearer 1|0", None),
            ("Bearer 0", None),
            ("Bearer ", None),
            ("1|abc", None),
            ("Basic 1|abc", None),
            ("", None),
        ] {
            assert_eq!(bearer(header).and_then(parts), want, "{header}");
        }
    }

    #[test]
    fn a_new_token_is_forty_letters_and_digits() {
        let text = entropy().unwrap();
        assert_eq!(text.len(), 40);
        assert!(text.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert_ne!(text, entropy().unwrap());
        assert_eq!(format!("{:08x}", crc32b(b"123456789")), "cbf43926");
        assert!(equal("ab", "ab") && !equal("ab", "ac") && !equal("ab", "abc"));
    }
}
