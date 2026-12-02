//! One HTTP exchange.

/// The method of a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Method {
    /// `GET`.
    Get,
    /// `HEAD`.
    Head,
    /// `POST`.
    Post,
    /// `PUT`.
    Put,
    /// `PATCH`.
    Patch,
    /// `DELETE`.
    Delete,
}

impl Method {
    /// The method as a request line spells it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Head => "HEAD",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// A request, with its whole body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The method.
    pub method: Method,
    /// The absolute address, with its query.
    pub url: String,
    /// The headers, in the order they are sent.
    pub headers: Vec<(String, String)>,
    /// The body, empty when the request has none.
    pub body: Vec<u8>,
}

impl Request {
    /// The first value of the header `name`, whatever case the request
    /// writes it in.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// A response, with its whole body. A status that reports a failure is still
/// a response; only a request that got none is an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The headers, with their names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl Response {
    /// The first value of the header `name`, whatever case the response
    /// writes it in.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// `text` as one segment of a path or one name or value of a query: every
/// byte but the unreserved characters of RFC 3986 (letters, digits, `-`,
/// `.`, `_` and `~`) written as `%XX`, as SigV4 and GitHub require.
#[must_use]
pub fn percent_encode(text: &str) -> String {
    encode(text, |_| false)
}

/// `text` as a path of segments, each encoded as [`percent_encode`] does,
/// with the `/` between them kept.
#[must_use]
pub fn percent_encode_path(text: &str) -> String {
    encode(text, |byte| byte == b'/')
}

fn encode(text: &str, kept: impl Fn(u8) -> bool) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') || kept(byte) {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// `text` with each `%XX` read back as its byte, and any other `%` kept.
#[must_use]
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| text.get(index + 1..index + 3))
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        if let Some(byte) = escaped {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_unreserved_characters_stay_as_they_are() {
        let unreserved = "AZaz09-._~";
        assert_eq!(percent_encode(unreserved), unreserved);
        // SigV4 encodes a space as %20, never +, and every reserved character,
        // with upper-case hexadecimal digits.
        assert_eq!(percent_encode("a b+c=d/e:f*g"), "a%20b%2Bc%3Dd%2Fe%3Af%2Ag");
        assert_eq!(percent_encode("prod:hub a"), "prod%3Ahub%20a");
        assert_eq!(percent_encode("caf\u{e9}"), "caf%C3%A9");
        assert_eq!(percent_encode("%"), "%25");
    }

    #[test]
    fn a_path_keeps_its_slashes() {
        assert_eq!(percent_encode_path("a b/c+d.e~"), "a%20b/c%2Bd.e~");
        assert_eq!(percent_encode_path("release/hub api"), "release/hub%20api");
        assert_eq!(percent_encode_path("/v1//x"), "/v1//x");
    }

    #[test]
    fn decoding_reads_back_what_encoding_wrote() {
        for text in ["a b/c+d.e~", "caf\u{e9} %", "100%", "%zz"] {
            assert_eq!(percent_decode(&percent_encode(text)), text);
        }
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
    }

    #[test]
    fn request_and_response_headers_are_found_in_any_case() {
        let request = Request {
            method: Method::Get,
            url: "/".to_owned(),
            headers: vec![("Host".to_owned(), "127.0.0.1".to_owned())],
            body: Vec::new(),
        };
        assert_eq!(request.header("host"), Some("127.0.0.1"));
        assert_eq!(request.header("HOST"), Some("127.0.0.1"));
        assert_eq!(request.header("accept"), None);

        let response = Response {
            status: 200,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: Vec::new(),
        };
        assert_eq!(response.header("content-type"), Some("application/json"));
        assert_eq!(response.header("CONTENT-TYPE"), Some("application/json"));
        assert_eq!(response.header("etag"), None);
    }
}
