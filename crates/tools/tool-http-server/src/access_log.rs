//! The access log: one line for each request, written when its response head
//! is ready.

use crate::http_app::{format_file_size, raw_query_or_empty};
use percent_encoding::{CONTROLS, utf8_percent_encode};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use tracing::{debug, error, info};
use warp::http::header::{CONTENT_LENGTH, HeaderMap, USER_AGENT};
use warp::http::{Method, StatusCode};
use warp::path::FullPath;
use warp::reject::{InvalidHeader, Rejection};
use warp::reply::Response;
use warp::{Filter, Reply};

/// The log target of the request lines, for a level filter of their own.
pub const ACCESS_LOG_TARGET: &str = "http_server::access_log";

/// Wraps `routes` so that every request ends in a response and one info line.
/// Rejections become their responses in here, so the line of a 404 or a 400
/// carries the status that the client receives.
pub fn with_access_log<F>(
    routes: F,
) -> impl Filter<Extract = (Response,), Error = Infallible> + Clone + Send + Sync + 'static
where
    F: Filter<Extract = (Response,), Error = Rejection> + Clone + Send + Sync + 'static,
{
    warp::any()
        .map(Instant::now)
        .and(warp::addr::remote())
        .and(warp::method())
        .and(warp::path::full())
        .and(raw_query_or_empty())
        // Never rejects, unlike the filters for a single header, so a request
        // with an odd User-Agent still gets its answer and its line.
        .and(warp::header::headers_cloned())
        .and(routes.recover(answer_rejection).unify())
        .map(
            |started: Instant,
             client: Option<SocketAddr>,
             method: Method,
             path: FullPath,
             raw_query: String,
             headers: HeaderMap,
             response: Response| {
                info!(
                    target: ACCESS_LOG_TARGET,
                    "{}",
                    request_line(client, &method, path.as_str(), &raw_query, &response, started.elapsed())
                );
                debug!(
                    target: ACCESS_LOG_TARGET,
                    client = ?client,
                    user_agent = ?headers.get(USER_AGENT),
                    "User agent of a request"
                );
                response
            },
        )
}

/// Renders one request line: client, method, path with query, status, response
/// size, and the time to the response head. The size is the response's
/// `Content-Length`, or `-` for a response that has none yet. The path and the
/// query stay percent-encoded, and every control or non-ASCII byte left in
/// them is encoded too, so a request cannot forge a line or send an escape
/// code to the terminal.
fn request_line(
    client: Option<SocketAddr>,
    method: &Method,
    path: &str,
    raw_query: &str,
    response: &Response,
    elapsed: Duration,
) -> String {
    let client = client.map_or_else(|| "-".to_string(), |client| client.to_string());
    let mut target = utf8_percent_encode(path, CONTROLS).to_string();
    if !raw_query.is_empty() {
        target.push('?');
        target.extend(utf8_percent_encode(raw_query, CONTROLS));
    }
    let size = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse().ok())
        .map_or_else(|| "-".to_string(), format_file_size);

    format!(
        "{client} {method} {target} {} {size} {}ms",
        response.status().as_u16(),
        elapsed.as_millis()
    )
}

/// Turns a rejection into the response the client gets: an empty 404, a 400
/// that names the invalid header, or a 500 with one error line for anything
/// else.
async fn answer_rejection(rejection: Rejection) -> Result<Response, Infallible> {
    if rejection.is_not_found() {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }
    if let Some(invalid_header) = rejection.find::<InvalidHeader>() {
        return Ok(
            warp::reply::with_status(invalid_header.to_string(), StatusCode::BAD_REQUEST)
                .into_response(),
        );
    }

    error!(rejection = ?rejection, "Unexpected rejection; answering 500");
    Ok(StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use warp::http::header::HeaderValue;

    fn response(status: StatusCode, content_length: Option<u64>) -> Response {
        let mut response = status.into_response();
        if let Some(length) = content_length {
            response
                .headers_mut()
                .insert(CONTENT_LENGTH, HeaderValue::from(length));
        }
        response
    }

    #[test]
    fn request_line_names_client_target_status_size_and_time() {
        let line = request_line(
            Some("192.168.1.20:52144".parse().unwrap()),
            &Method::GET,
            "/a.txt",
            "x=1",
            &response(StatusCode::OK, Some(1229)),
            Duration::from_micros(3_900),
        );

        assert_eq!(line, "192.168.1.20:52144 GET /a.txt?x=1 200 1.2 KB 3ms");
    }

    #[test]
    fn request_line_shows_a_dash_for_what_is_not_known() {
        let line = request_line(
            None,
            &Method::HEAD,
            "/",
            "",
            &response(StatusCode::NOT_FOUND, None),
            Duration::ZERO,
        );

        assert_eq!(line, "- HEAD / 404 - 0ms");
    }

    #[test]
    fn request_line_encodes_controls_and_non_ascii_and_decodes_nothing() {
        let line = request_line(
            None,
            &Method::GET,
            "/caf\u{e9}%0A%1B[31m",
            "q=\u{1b}[2J\n\u{202e}",
            &response(StatusCode::OK, None),
            Duration::ZERO,
        );

        assert_eq!(
            line,
            "- GET /caf%C3%A9%0A%1B[31m?q=%1B[2J%0A%E2%80%AE 200 - 0ms"
        );
    }

    #[derive(Debug)]
    struct Unforeseen;
    impl warp::reject::Reject for Unforeseen {}

    #[tokio::test]
    async fn an_unforeseen_rejection_answers_500_without_its_text() {
        let routes =
            warp::any().and_then(|| async { Err::<Response, _>(warp::reject::custom(Unforeseen)) });

        let answer = warp::test::request().reply(&with_access_log(routes)).await;

        assert_eq!(answer.status(), 500);
        assert!(answer.body().is_empty());
    }
}
