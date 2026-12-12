pub struct JwtClaims {
    pub client_id: String,
    pub exp: u64,
}

pub fn jwt_claims(token: &str) -> Option<JwtClaims> {
    #[derive(serde::Deserialize)]
    struct C {
        client_id: String,
        exp: u64,
    }
    let mut parts = token.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    let c: C = serde_json::from_slice(&b64url_decode(payload)?).ok()?;
    Some(JwtClaims {
        client_id: c.client_id,
        exp: c.exp,
    })
}

pub fn needs_refresh(exp: u64, now: u64) -> bool {
    now + 60 >= exp
}

fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.trim_end_matches('=').bytes() {
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

pub fn is_fresh(token: &str, now: u64) -> bool {
    !token.is_empty() && jwt_claims(token).is_none_or(|c| !needs_refresh(c.exp, now))
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_client_id_and_exp_from_jwt() {
        let t = "eyJhbGciOiJSUzI1NiJ9.eyJjbGllbnRfaWQiOiJBYkMiLCJleHAiOjE3OTY3MjU1NzYsIngiOiJcdTAwZTk_In0.sig";
        let c = jwt_claims(t).unwrap();
        assert_eq!(c.client_id, "AbC");
        assert_eq!(c.exp, 1796725576);
    }

    #[test]
    fn opaque_token_has_no_claims() {
        assert!(jwt_claims("2-123456-7890-AbCdEf").is_none());
    }

    #[test]
    fn refresh_a_minute_before_expiry() {
        assert!(!needs_refresh(1000, 900));
        assert!(needs_refresh(1000, 940));
        assert!(needs_refresh(1000, 2000));
    }

    #[test]
    fn fresh_token_check() {
        let t = "eyJhbGciOiJSUzI1NiJ9.eyJjbGllbnRfaWQiOiJBYkMiLCJleHAiOjE3OTY3MjU1NzYsIngiOiJcdTAwZTk_In0.sig";
        assert!(is_fresh(t, 1796725576 - 3600));
        assert!(!is_fresh(t, 1796725576 - 30));
        assert!(is_fresh("2-123456-7890-AbCdEf", 0));
        assert!(!is_fresh("", 0));
    }
}
