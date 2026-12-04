//! The HTML shell shared by the server-rendered pages: the auth forms (#156, #157, #1545) and
//! the takedown process (#68).
//!
//! Each page is one small document with the same style, so a browser gets a readable form without
//! the server carrying a template engine or CSS files.

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

pub(crate) fn html_page(status: StatusCode, html: String, cookie: Option<String>) -> Response {
    let mut response = html.into_response();
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    if let Some(cookie) = cookie {
        // The auth module owns the cookie names and flags; a page only passes the line through.
        response.headers_mut().insert(
            header::SET_COOKIE,
            HeaderValue::from_str(&cookie).expect("an ASCII cookie"),
        );
    }
    response
}

pub(crate) fn page(title: &str, content: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title}</title><style>{PAGE_STYLE}</style></head>\
         <body><main>{content}</main></body></html>"
    )
}

pub(crate) const PAGE_STYLE: &str = "body{font-family:system-ui,sans-serif;max-width:22rem;margin:3rem auto;\
padding:0 1rem;line-height:1.5}label{display:block;margin-top:.75rem}input{width:100%;box-sizing:\
border-box;padding:.45rem;font:inherit}button{margin-top:1.25rem;padding:.5rem 1rem;font:inherit}\
input:focus-visible,button:focus-visible,a:focus-visible{outline:2px solid #0b5fff;outline-offset:\
2px}.error{color:#b00020}.hint{color:#555;font-size:.9em}";

/// HTML-escape text that may come from outside the server (form values, replay headers, the
/// contact address).
pub(crate) fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}
