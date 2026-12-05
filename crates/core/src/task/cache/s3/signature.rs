//! AWS Signature Version 4, for the requests to the bucket.
//!
//! Pure code over SHA-256. HMAC is written here, in a few lines, over
//! `sha2`, which the workspace already uses: the crates that wrap it add a
//! dependency tree for what is one short function, which the tests below
//! check against RFC 4231's vectors.

use sha2::{Digest, Sha256};
use urepo_sys::Timestamp;

use crate::task::cache::s3::credentials::Credentials;

/// The algorithm's name, which opens the string to sign and the header.
const ALGORITHM: &str = "AWS4-HMAC-SHA256";

/// A request as the signature sees it.
pub(crate) struct Unsigned<'a> {
    /// The method, such as `GET`.
    pub method: &'a str,
    /// The path as sent, percent-encoded once, as S3 wants it.
    pub path: &'a str,
    /// The query as name and value pairs, not encoded.
    pub query: &'a [(&'a str, &'a str)],
    /// The headers to sign, as name and value pairs with the names in lower
    /// case.
    pub headers: &'a [(&'a str, &'a str)],
    /// The hash of the body in lower-case hexadecimal.
    pub payload_hash: &'a str,
    /// When it is signed, as [`amz_date`] writes it.
    pub date_time: &'a str,
}

/// Signs requests for one region and service with one key.
pub(crate) struct Signer<'a> {
    pub credentials: &'a Credentials,
    pub region: &'a str,
    pub service: &'a str,
}

impl Signer<'_> {
    /// The value of the `Authorization` header of `request`.
    pub(crate) fn authorization(&self, request: &Unsigned<'_>) -> String {
        let mut headers = request.headers.to_vec();
        headers.sort_unstable();
        let signed_headers: Vec<&str> = headers.iter().map(|(name, _)| *name).collect();
        let signed_headers = signed_headers.join(";");

        let mut query: Vec<(String, String)> = request
            .query
            .iter()
            .map(|(name, value)| {
                (
                    urepo_sys::percent_encode(name),
                    urepo_sys::percent_encode(value),
                )
            })
            .collect();
        query.sort_unstable();
        let query: Vec<String> = query
            .into_iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();

        let mut canonical = format!(
            "{}\n{}\n{}\n",
            request.method,
            request.path,
            query.join("&")
        );
        for (name, value) in &headers {
            canonical.push_str(&format!("{name}:{}\n", value.trim()));
        }
        canonical.push_str(&format!("\n{signed_headers}\n{}", request.payload_hash));

        let day = &request.date_time[..8];
        let scope = format!("{day}/{}/{}/aws4_request", self.region, self.service);
        let to_sign = format!(
            "{ALGORITHM}\n{}\n{scope}\n{}",
            request.date_time,
            hex(&Sha256::digest(canonical.as_bytes()))
        );
        let secret = format!("AWS4{}", self.credentials.secret_access_key);
        let mut key = hmac(secret.as_bytes(), day.as_bytes());
        for part in [self.region, self.service, "aws4_request"] {
            key = hmac(&key, part.as_bytes());
        }
        let signature = hex(&hmac(&key, to_sign.as_bytes()));
        format!(
            "{ALGORITHM} Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
            self.credentials.access_key_id
        )
    }
}

/// `when` as the date headers of a signed request write it, such as
/// `20261201T140211Z`.
pub(crate) fn amz_date(when: Timestamp) -> String {
    when.to_string().replace(['-', ':'], "")
}

/// The SHA-256 hash of `bytes` in lower-case hexadecimal, as a signed
/// request names its body.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// HMAC-SHA256 (RFC 2104).
fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0_u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner = Sha256::new()
        .chain_update(block.map(|byte| byte ^ 0x36))
        .chain_update(message)
        .finalize();
    Sha256::new()
        .chain_update(block.map(|byte| byte ^ 0x5c))
        .chain_update(inner)
        .finalize()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test cases 1, 2 and 6 of RFC 4231 section 4: a short key, a key that
    // is a word, and a key longer than the block.
    #[test]
    fn hmac_matches_rfc_4231() {
        assert_eq!(
            hex(&hmac(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(&hmac(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(&hmac(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    fn example() -> Credentials {
        Credentials {
            access_key_id: "AKIDEXAMPLE".to_owned(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".to_owned(),
            session_token: None,
        }
    }

    fn authorize(query: &[(&str, &str)]) -> String {
        let credentials = example();
        let signer = Signer {
            credentials: &credentials,
            region: "us-east-1",
            service: "service",
        };
        signer.authorization(&Unsigned {
            method: "GET",
            path: "/",
            query,
            headers: &[
                ("host", "example.amazonaws.com"),
                ("x-amz-date", "20150830T123600Z"),
            ],
            payload_hash: &sha256_hex(b""),
            date_time: "20150830T123600Z",
        })
    }

    fn signature(authorization: &str) -> &str {
        let (_, signature) = authorization
            .rsplit_once("Signature=")
            .expect("an authorization ends with its signature");
        signature
    }

    // The AWS Signature Version 4 test suite, case `get-vanilla`: its
    // request is `GET /` on host `example.amazonaws.com` at
    // 20150830T123600Z, signed for `us-east-1/service` with the example key.
    #[test]
    fn get_vanilla_signs_as_the_aws_test_suite_does() {
        assert_eq!(
            authorize(&[]),
            "AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/20150830/us-east-1/service/aws4_request, \
             SignedHeaders=host;x-amz-date, \
             Signature=5fa00fa31553b73ebf1942676e86291e8372ff2a2260956d9b8aae1d763fbf31"
        );
    }

    // The same suite, case `get-vanilla-query-order-key-case`: the query
    // `Param2=value2&Param1=value1` is sorted by name before it is signed.
    #[test]
    fn get_vanilla_query_order_key_case_sorts_the_query() {
        assert_eq!(
            signature(&authorize(&[("Param2", "value2"), ("Param1", "value1")])),
            "b97d918cfa904a5beff61c982a1b6f458b799221646efd99d3219ec94cdf2500"
        );
    }

    #[test]
    fn a_date_is_written_without_separators() {
        let when = Timestamp::from_unix(std::time::Duration::from_secs(1_796_133_731));
        assert_eq!(amz_date(when), "20261201T140211Z");
    }
}
