//! One small HTTP/1.1 request per connection. No routing by URL parameters,
//! streaming bodies, redirects, cookies, or cross-origin responses.

use std::sync::Arc;

const MAX_HEADERS: usize = 40;
const MAX_CONTROL: usize = 48;
const PREFLIGHT: &str = "Access-Control-Request-";
pub(super) const MAX_REQUEST: usize = 8192;

pub(super) enum Request<'a> {
    Page,
    Pair(&'a str),
    Control(&'a str, Action<'a>),
}

#[derive(Clone, Copy)]
pub(super) enum Action<'a> {
    State,
    Send(u32, &'a str),
    Leave,
}

pub(super) enum Reply {
    Json(String),
    Empty,
    Bad,
    Forbidden,
    Missing,
    Large,
    Limited,
}

pub(super) struct Site {
    authority: String,
    origin: String,
    pub page: Arc<[u8]>,
}

impl Site {
    pub fn new(authority: String, page: &str) -> Self {
        Self {
            origin: format!("http://{authority}"),
            authority,
            page: response("200 OK", "text/html", page),
        }
    }

    /// None means more bytes are needed, up to the fixed input limit.
    pub fn parse<'a>(&self, bytes: &'a [u8]) -> Result<Option<Request<'a>>, Reply> {
        if bytes.len() > MAX_REQUEST {
            return Err(Reply::Large);
        }
        let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
        let mut request = httparse::Request::new(&mut headers);
        let offset = match request.parse(bytes) {
            Ok(httparse::Status::Complete(offset)) => offset,
            Ok(httparse::Status::Partial) if bytes.len() < MAX_REQUEST => return Ok(None),
            Ok(_) | Err(httparse::Error::TooManyHeaders) => return Err(Reply::Large),
            Err(_) => return Err(Reply::Bad),
        };
        let header = |name: &str| -> Result<Option<&'a str>, Reply> {
            let mut fields = request
                .headers
                .iter()
                .filter(|h| h.name.eq_ignore_ascii_case(name));
            let Some(field) = fields.next() else {
                return Ok(None);
            };
            if fields.next().is_some() {
                return Err(Reply::Bad);
            }
            std::str::from_utf8(field.value)
                .map(Some)
                .map_err(|_| Reply::Bad)
        };
        if request.version != Some(1)
            || header("Transfer-Encoding")?.is_some()
            || header("Content-Encoding")?.is_some()
            || header("Expect")?.is_some()
            || header("Upgrade")?.is_some()
        {
            return Err(Reply::Bad);
        }
        let post = request.method == Some("POST");
        let origin = header("Origin")?;
        if header("Host")? != Some(self.authority.as_str())
            || (post || origin.is_some()) && origin != Some(self.origin.as_str())
            || header("Sec-Fetch-Site")?
                .is_some_and(|site| site != "same-origin" && (post || site != "none"))
            || request.headers.iter().any(|h| {
                h.name
                    .get(..PREFLIGHT.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(PREFLIGHT))
            })
        {
            return Err(Reply::Forbidden);
        }
        let length = match header("Content-Length")? {
            None => 0,
            Some(value) if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) => {
                value.parse::<usize>().map_err(|_| Reply::Large)?
            }
            _ => return Err(Reply::Bad),
        };
        if length > MAX_CONTROL || offset + length > MAX_REQUEST {
            return Err(Reply::Large);
        }
        let body = &bytes[offset..];
        if body.len() < length {
            return Ok(None);
        }
        if body.len() > length {
            return Err(Reply::Bad);
        }
        let code = header("X-Sue-Code")?;
        let ticket = header("X-Sue-Ticket")?;
        let kind = header("Content-Type")?;
        match (request.method, request.path) {
            (Some("GET"), Some("/")) if body.is_empty() && code.is_none() && ticket.is_none() => {
                Ok(Some(Request::Page))
            }
            (Some("POST"), Some("/pair")) if body.is_empty() && ticket.is_none() => {
                let code = code
                    .filter(|v| v.len() == 6 && v.bytes().all(|c| c.is_ascii_digit()))
                    .ok_or(Reply::Forbidden)?;
                Ok(Some(Request::Pair(code)))
            }
            (Some("POST"), Some(path @ ("/state" | "/send" | "/leave"))) if code.is_none() => {
                let ticket = ticket
                    .filter(|v| v.len() == 32 && v.bytes().all(|c| c.is_ascii_hexdigit()))
                    .ok_or(Reply::Forbidden)?;
                let action = match path {
                    "/state" if body.is_empty() => Action::State,
                    "/leave" if body.is_empty() => Action::Leave,
                    "/send" if kind.is_some_and(plain) => {
                        if body.is_empty()
                            || !body.iter().all(|b| {
                                b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'#' | b'=')
                            })
                        {
                            return Err(Reply::Bad);
                        }
                        let serial = header("X-Sue-Serial")?
                            .filter(|v| v.bytes().all(|c| c.is_ascii_digit()))
                            .and_then(|v| v.parse::<u32>().ok())
                            .filter(|n| *n > 0)
                            .ok_or(Reply::Bad)?;
                        Action::Send(serial, std::str::from_utf8(body).map_err(|_| Reply::Bad)?)
                    }
                    _ => return Err(Reply::Bad),
                };
                Ok(Some(Request::Control(ticket, action)))
            }
            _ => Err(Reply::Missing),
        }
    }
}

fn plain(value: &str) -> bool {
    let mut fields = value.split(';').map(str::trim);
    fields
        .next()
        .is_some_and(|kind| kind.eq_ignore_ascii_case("text/plain"))
        && fields
            .next()
            .is_none_or(|charset| charset.eq_ignore_ascii_case("charset=utf-8"))
        && fields.next().is_none()
}

impl Reply {
    pub(super) fn wire(self) -> Arc<[u8]> {
        let status = match self {
            Self::Json(data) => return response("200 OK", "application/json", &data),
            Self::Empty => "204 No Content",
            Self::Bad => "400 Bad Request",
            Self::Forbidden => "403 Forbidden",
            Self::Missing => "404 Not Found",
            Self::Large => "413 Content Too Large",
            Self::Limited => "429 Too Many Requests",
        };
        response(status, "text/plain", "")
    }
}

fn response(status: &str, kind: &str, body: &str) -> Arc<[u8]> {
    use std::fmt::Write as _;
    let mut text = format!(
        "HTTP/1.1 {status}\r\n\
         Connection: close\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: same-origin\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Cross-Origin-Resource-Policy: same-origin\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n"
    );
    if status != "204 No Content" {
        let _ = write!(
            text,
            "Content-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\n",
            body.len()
        );
    }
    text.push_str("\r\n");
    text.push_str(body);
    text.into_bytes().into()
}
