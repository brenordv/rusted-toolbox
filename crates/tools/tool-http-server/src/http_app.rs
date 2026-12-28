use crate::access_log::with_access_log;
use crate::conditional::{if_range_allows, not_modified, strong_etag};
use crate::models::{DirEntry, FileEntry, MediaKind, ServerConfig, media_kind};
use crate::range::{RangeOutcome, parse_byte_range};
use crate::reachable::{banner, reachable_addresses};
use crate::shown_path::shown_path;
use crate::zip_stream::{serve_directory_zip, serve_selection_zip};
use anyhow::{Context, Result};
use common_cli::broken_pipe::{BrokenPipe, write_out};
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::net::TcpListener;
use tokio_util::io::ReaderStream;
use tracing::{debug, error, info, warn};
use warp::http::StatusCode;
use warp::http::header::{
    ACCEPT_RANGES, ALLOW, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, HeaderValue,
    LAST_MODIFIED, LOCATION,
};
use warp::{Filter, Reply};

/// Read-buffer size for streamed file responses.
const STREAM_BUFFER_SIZE: usize = 64 * 1024;

/// Characters percent-encoded inside href path segments: everything that would
/// terminate the path early (`?`, `#`), break out of a quoted attribute
/// (`"`, `'`, `<`, `>`, backtick), corrupt decoding (`%`, space), end a URL
/// scheme (`:`, or `backup:2026.txt` is a link to the scheme `backup`), or
/// read as a slash in a browser (`\`).
const HREF_SEGMENT_ENCODE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'\'')
    .add(b'<')
    .add(b'>')
    .add(b'`')
    .add(b'#')
    .add(b'?')
    .add(b'%')
    .add(b':')
    .add(b'\\');

/// The request headers that drive conditional and ranged file responses.
#[derive(Clone, Copy, Default)]
struct RequestHeaders<'a> {
    range: Option<&'a str>,
    if_range: Option<&'a str>,
    if_none_match: Option<&'a str>,
    if_modified_since: Option<&'a str>,
}

/// Upper bound on `pick` parameters per request, so a request bounds its own
/// validation work (each pick costs filesystem calls) before any zip build
/// slot is consulted.
const MAX_PICKS: usize = 512;

/// The query parameters the server understands. Parsed from the raw query
/// string so repeated `pick` keys survive; a redirect hands on `raw`, and
/// nothing else reads the rest of the query.
#[derive(Debug, Default, PartialEq)]
struct QueryOptions {
    raw: String,
    download: Option<String>,
    picks: Vec<String>,
}

/// Parses the raw query string with the decoder behind warp's typed query
/// filter, giving that filter's decoding semantics: plus-as-space,
/// percent-decoding, lossy UTF-8, bare keys as empty values. `download`
/// collapses to its last occurrence, as a map extraction would; `pick` values
/// are collected in request order.
fn parse_query(raw: &str) -> Result<QueryOptions, serde_urlencoded::de::Error> {
    let pairs: Vec<(String, String)> = serde_urlencoded::from_str(raw)?;
    let mut options = QueryOptions {
        raw: raw.to_string(),
        ..Default::default()
    };
    for (key, value) in pairs {
        match key.as_str() {
            "download" => options.download = Some(value),
            "pick" => options.picks.push(value),
            _ => {}
        }
    }
    Ok(options)
}

/// Extracts the raw query string, or an empty string when the request has no
/// query at all (warp's `query::raw` rejects that case instead of defaulting).
pub(crate) fn raw_query_or_empty()
-> impl Filter<Extract = (String,), Error = std::convert::Infallible> + Clone {
    warp::query::raw().or_else(|_| async { Ok::<_, std::convert::Infallible>((String::new(),)) })
}

/// Composes the server's single route: every request, whatever its path,
/// method, or query, funnels through [`handle_request`] and its security
/// checks. Exposed as a seam so tests can drive the composed route through
/// `warp::test` without binding a socket.
fn build_routes(
    root_path: PathBuf,
    serve_hidden: bool,
) -> impl Filter<Extract = (warp::reply::Response,), Error = warp::Rejection>
+ Clone
+ Send
+ Sync
+ 'static {
    warp::path::full()
        .and(warp::method())
        .and(warp::header::optional::<String>("range"))
        .and(warp::header::optional::<String>("if-range"))
        .and(warp::header::optional::<String>("if-none-match"))
        .and(warp::header::optional::<String>("if-modified-since"))
        .and(raw_query_or_empty())
        .and_then(
            move |path: warp::path::FullPath,
                  method: warp::http::Method,
                  range: Option<String>,
                  if_range: Option<String>,
                  if_none_match: Option<String>,
                  if_modified_since: Option<String>,
                  raw_query: String| {
                let root_path = root_path.clone();
                async move {
                    let query = match parse_query(&raw_query) {
                        Ok(query) => query,
                        // Mirrors warp's own mapping of query rejections.
                        Err(_) => {
                            return Ok(warp::reply::with_status(
                                "Invalid query string",
                                StatusCode::BAD_REQUEST,
                            )
                            .into_response());
                        }
                    };
                    handle_request(
                        root_path,
                        path.as_str(),
                        method,
                        serve_hidden,
                        RequestHeaders {
                            range: range.as_deref(),
                            if_range: if_range.as_deref(),
                            if_none_match: if_none_match.as_deref(),
                            if_modified_since: if_modified_since.as_deref(),
                        },
                        &query,
                    )
                    .await
                }
            },
        )
}

/// Listens on the configured address, prints the banner, and serves requests
/// until Ctrl+C.
///
/// # Errors
/// Fails before the banner when the address cannot be bound, for example when
/// another program holds the port.
pub async fn start_server(config: ServerConfig) -> Result<()> {
    let routes = with_access_log(build_routes(config.root_path.clone(), config.serve_hidden));

    let addr: SocketAddr = (config.host, config.port).into();
    let listener = TcpListener::bind(addr).await.with_context(|| {
        format!("Cannot listen on {addr} (choose another --port, or check --host)")
    })?;

    // The banner is informational; a dead stdout must not stop the server.
    let banner_text = banner(
        addr,
        &reachable_addresses(config.host, if_addrs::get_if_addrs),
    );
    if let Err(error) = write_out(&mut std::io::stdout(), banner_text.as_bytes()) {
        if error.is::<BrokenPipe>() {
            debug!("Startup banner skipped: stdout closed by the consumer");
        } else {
            warn!("Startup banner not printed: {error:#}");
        }
    }

    warp::serve(routes)
        .incoming(listener)
        .graceful(async {
            match tokio::signal::ctrl_c().await {
                Ok(()) => info!("Shutdown signal received, stopping server"),
                Err(e) => {
                    error!(error = %e, "shutdown signal listener failed; stopping the server")
                }
            }
        })
        .run()
        .await;

    Ok(())
}

async fn handle_request(
    root_path: PathBuf,
    request_path: &str,
    method: warp::http::Method,
    serve_hidden: bool,
    headers: RequestHeaders<'_>,
    query: &QueryOptions,
) -> Result<warp::reply::Response, warp::Rejection> {
    let head_only = method == warp::http::Method::HEAD;
    if method != warp::http::Method::GET && !head_only {
        let mut response = warp::reply::with_status(
            "Method not allowed",
            warp::http::StatusCode::METHOD_NOT_ALLOWED,
        )
        .into_response();
        response
            .headers_mut()
            .insert(ALLOW, HeaderValue::from_static("GET, HEAD"));
        return Ok(response);
    }

    let mut response = resolve_and_serve(
        root_path,
        request_path,
        serve_hidden,
        head_only,
        headers,
        query,
    )
    .await?;

    // A HEAD answer is the GET answer minus the body; the security checks
    // and header production above are method-agnostic on purpose.
    if head_only {
        *response.body_mut() = Default::default();
    }
    Ok(response)
}

/// Resolves the request path inside the web root and serves the file,
/// directory listing, index file, or zip download it names. Every branch
/// runs after the traversal and hidden-segment checks.
async fn resolve_and_serve(
    root_path: PathBuf,
    request_path: &str,
    serve_hidden: bool,
    head_only: bool,
    headers: RequestHeaders<'_>,
    query: &QueryOptions,
) -> Result<warp::reply::Response, warp::Rejection> {
    // Decode URL path
    let decoded_path = percent_decode_str(request_path)
        .decode_utf8()
        .map_err(|_| warp::reject::not_found())?;

    // Remove the leading slash and resolve a path
    let relative_path = decoded_path.trim_start_matches('/');
    if leaves_the_root_on_join(relative_path) {
        return Err(warp::reject::not_found());
    }
    let file_path = if relative_path.is_empty() {
        root_path.clone()
    } else {
        root_path.join(relative_path)
    };

    // Security check: ensure the path is within the root directory
    let canonical_file_path = match file_path.canonicalize() {
        Ok(path) => path,
        Err(_) => return Err(warp::reject::not_found()),
    };

    let canonical_root_path = match root_path.canonicalize() {
        Ok(path) => path,
        Err(_) => return Err(warp::reject::not_found()),
    };

    // Block access to hidden files/directories unless explicitly enabled.
    // Both the URL path and the canonicalized target are screened: the URL
    // check alone would let a non-hidden symlink inside the root alias a
    // hidden sibling into view.
    if !may_be_served(&canonical_file_path, &canonical_root_path, serve_hidden)
        || (!serve_hidden && contains_hidden_segment(relative_path))
    {
        return Err(warp::reject::not_found());
    }

    if !canonical_file_path.exists() {
        return Err(warp::reject::not_found());
    }

    if canonical_file_path.is_file() {
        // Serve the file
        serve_file(&canonical_file_path, headers).await
    } else if canonical_file_path.is_dir() {
        // An explicit download request wins over index files, so a directory
        // carrying an index.html can still be fetched as an archive. A request
        // with `pick` parameters serves exactly the validated selection or
        // fails whole: a fallback to the full directory would hand the client
        // files that it did not pick.
        if query.download.as_deref() == Some("zip") {
            if query.picks.is_empty() {
                return serve_directory_zip(&canonical_file_path, serve_hidden, head_only).await;
            }
            let roots = validate_picks(&canonical_file_path, &query.picks, serve_hidden)?;
            return serve_selection_zip(&canonical_file_path, roots, serve_hidden, head_only).await;
        }

        // Check for index files. One that links outside the root, or to a
        // hidden file, is no index, just as its own URL is a 404.
        let index_files = ["index.html", "index.htm"];
        for index_file in &index_files {
            let index_path = canonical_file_path.join(index_file);
            let is_index = index_path.canonicalize().is_ok_and(|target| {
                target.is_file() && may_be_served(&target, &canonical_root_path, serve_hidden)
            });
            if !is_index {
                continue;
            }
            // The page's relative links resolve against the folder only when
            // the URL ends in a slash.
            return if request_path.is_empty() || request_path.ends_with('/') {
                serve_file(&index_path, headers).await
            } else {
                Ok(redirect_to_folder(request_path, &query.raw))
            };
        }

        // No index file found, serve directory listing
        serve_directory_listing(
            &canonical_file_path,
            &canonical_root_path,
            request_path,
            serve_hidden,
        )
        .await
    } else {
        Err(warp::reject::not_found())
    }
}

/// Whether a canonical path lies inside the canonical root and, unless hidden
/// entries are served, has no hidden segment below it.
fn may_be_served(canonical: &Path, canonical_root: &Path, serve_hidden: bool) -> bool {
    canonical
        .strip_prefix(canonical_root)
        .is_ok_and(|relative| {
            serve_hidden
                || !relative
                    .components()
                    .any(|c| c.as_os_str().to_string_lossy().starts_with('.'))
        })
}

/// Redirects a folder URL to its form with a trailing slash, query included.
/// The location is relative to the last raw path segment and starts with `./`,
/// so no request path (`//host/sub` for one) can turn it into another host or
/// a scheme. A 307, because browsers keep a permanent redirect for the same
/// address and port, where the next run can serve another folder.
fn redirect_to_folder(request_path: &str, raw_query: &str) -> warp::reply::Response {
    let last_segment = request_path.rsplit('/').next().unwrap_or_default();
    let mut location = format!("./{last_segment}/");
    if !raw_query.is_empty() {
        location.push('?');
        location.push_str(raw_query);
    }

    let mut response = StatusCode::TEMPORARY_REDIRECT.into_response();
    insert_header_checked(
        &mut response,
        LOCATION,
        &utf8_percent_encode(&location, CONTROLS).to_string(),
    );
    response
}

/// Resolves the request's `pick` parameters against the canonicalized listed
/// directory into the canonical paths a selection archive will read.
/// All-or-nothing: any invalid pick fails the whole request, so a selection
/// is never served silently lighter than asked. One warning names the
/// offenders (capped) before the rejection, since the request line in the
/// access log does not say which of the picks caused its 404.
fn validate_picks(
    listed_dir: &Path,
    picks: &[String],
    serve_hidden: bool,
) -> Result<Vec<PathBuf>, warp::Rejection> {
    if picks.len() > MAX_PICKS {
        warn!(
            dir = %shown_path(listed_dir),
            picks = picks.len(),
            limit = MAX_PICKS,
            "Selection rejected: too many pick parameters"
        );
        return Err(warp::reject::not_found());
    }

    let mut invalid: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    let mut duplicates = 0usize;

    for pick in picks {
        match resolve_pick(listed_dir, pick, serve_hidden) {
            Some(path) => {
                if seen.insert(path.clone()) {
                    roots.push(path);
                } else {
                    duplicates += 1;
                }
            }
            None => invalid.push(pick.as_str()),
        }
    }

    if !invalid.is_empty() {
        let shown: Vec<&str> = invalid.iter().take(5).copied().collect();
        warn!(
            dir = %shown_path(listed_dir),
            invalid = invalid.len(),
            picks = ?shown,
            "Selection rejected: invalid pick parameters"
        );
        return Err(warp::reject::not_found());
    }
    if duplicates > 0 {
        debug!(
            dir = %shown_path(listed_dir),
            duplicates,
            "Dropped duplicate picks from the selection"
        );
    }

    Ok(roots)
}

/// Resolves one pick to its canonical path, or `None` when it is invalid.
/// Picks name direct children of the listed directory only: a single path
/// component, never `.` or `..`, no separators. A pick that is a symlink is
/// refused, since the archive walk never records symlinks. The canonicalized
/// result must stay under the listed directory, and its relative form is
/// screened for hidden segments the same way URL paths are (the pick itself
/// is lstat'ed as a non-link, but the two canonical checks stay as the
/// backstop should the entry change underneath this function).
fn resolve_pick(listed_dir: &Path, pick: &str, serve_hidden: bool) -> Option<PathBuf> {
    if pick.is_empty() || pick == "." || pick == ".." || pick.contains(['/', '\\']) {
        return None;
    }
    if leaves_the_root_on_join(pick) {
        return None;
    }
    // The pick must parse as exactly one normal path component.
    let mut components = Path::new(pick).components();
    if !matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    ) {
        return None;
    }
    if !serve_hidden && pick.starts_with('.') {
        return None;
    }

    let candidate = listed_dir.join(pick);
    let metadata = std::fs::symlink_metadata(&candidate).ok()?;
    if metadata.file_type().is_symlink() {
        return None;
    }

    let canonical = candidate.canonicalize().ok()?;
    may_be_served(&canonical, listed_dir, serve_hidden).then_some(canonical)
}

/// Serves a file as a streamed response. Without a `Range` header the whole
/// file goes out as a 200; a single satisfiable `bytes=` range goes out as a
/// 206 with `Content-Range`; an unsatisfiable one answers 416. Every
/// success response advertises `Accept-Ranges: bytes`, carries an exact
/// `Content-Length`, and (when the filesystem reports a modification time)
/// `Last-Modified` plus a strong metadata-based `ETag`. A request whose
/// `If-None-Match` or `If-Modified-Since` validator is still current is
/// answered with a bodyless 304 carrying those same validators, and that
/// check runs before any range processing because RFC 9110 §13.2.2 orders
/// the conditionals ahead of `Range`. A `Range` request
/// carrying an `If-Range` validator that no longer matches is served whole,
/// so a file replaced between range requests cannot splice inconsistent
/// bytes into a resumed download. The body is read in [`STREAM_BUFFER_SIZE`]
/// chunks, so large files never buffer whole in memory.
async fn serve_file(
    file_path: &Path,
    headers: RequestHeaders<'_>,
) -> Result<warp::reply::Response, warp::Rejection> {
    // The caller already screened this path with exists(), so a failure here
    // is a permission or I/O fault worth surfacing, even though the client
    // still just gets a 404.
    let mut file = match tokio::fs::File::open(file_path).await {
        Ok(file) => file,
        Err(error) => {
            warn!(path = %shown_path(file_path), error = %error, "Failed to open an existing file");
            return Err(warp::reject::not_found());
        }
    };
    let metadata = match file.metadata().await {
        Ok(metadata) => metadata,
        Err(error) => {
            warn!(path = %shown_path(file_path), error = %error, "Failed to stat an existing file");
            return Err(warp::reject::not_found());
        }
    };
    let len = metadata.len();
    // Validators come from this one stat of the open handle, so the bytes
    // streamed below can never belong to a different file than the one the
    // validators describe. A pre-epoch modification time is dropped here
    // because httpdate cannot format it; such a file serves without
    // validators.
    let modified = metadata
        .modified()
        .ok()
        .filter(|modified| modified.duration_since(UNIX_EPOCH).is_ok());
    let etag = modified.and_then(|modified| strong_etag(modified, len));

    if not_modified(
        headers.if_none_match,
        headers.if_modified_since,
        etag.as_deref(),
        modified,
    ) {
        let mut response = warp::reply::Response::default();
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        insert_validators(&mut response, modified, etag.as_deref());
        return Ok(response);
    }
    if headers.if_none_match.is_some() || headers.if_modified_since.is_some() {
        debug!(path = %shown_path(file_path), "Conditional validators stale; serving the full response");
    }

    let range_header = if if_range_allows(
        headers.if_range,
        etag.as_deref(),
        modified,
        SystemTime::now(),
    ) {
        headers.range
    } else {
        if headers.range.is_some() {
            debug!(path = %shown_path(file_path), "If-Range validator mismatch; serving the whole file");
        }
        None
    };

    let (status, span) = match parse_byte_range(range_header, len) {
        RangeOutcome::Full => (StatusCode::OK, 0..len),
        RangeOutcome::Partial(span) => (StatusCode::PARTIAL_CONTENT, span),
        RangeOutcome::Unsatisfiable => {
            let mut response =
                warp::reply::with_status("", StatusCode::RANGE_NOT_SATISFIABLE).into_response();
            insert_header_checked(&mut response, CONTENT_RANGE, &format!("bytes */{len}"));
            response
                .headers_mut()
                .insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
            return Ok(response);
        }
    };

    if span.start != 0
        && let Err(error) = file.seek(std::io::SeekFrom::Start(span.start)).await
    {
        warn!(path = %shown_path(file_path), error = %error, "Failed to seek to the requested range");
        return Err(warp::reject::not_found());
    }

    let mime_type = mime_guess::from_path(file_path)
        .first_or_octet_stream()
        .to_string();

    let stream = ReaderStream::with_capacity(file.take(span.end - span.start), STREAM_BUFFER_SIZE);
    let mut response = warp::reply::stream(stream).into_response();
    *response.status_mut() = status;

    insert_header_checked(&mut response, CONTENT_TYPE, &mime_type);
    response
        .headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from(span.end - span.start));
    response
        .headers_mut()
        .insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    insert_validators(&mut response, modified, etag.as_deref());
    if status == StatusCode::PARTIAL_CONTENT {
        insert_header_checked(
            &mut response,
            CONTENT_RANGE,
            &format!("bytes {}-{}/{}", span.start, span.end - 1, len),
        );
    }

    Ok(response)
}

/// Inserts the `Last-Modified` and `ETag` validators shared by the 200/206
/// file responses and the 304 revalidation answer.
fn insert_validators(
    response: &mut warp::reply::Response,
    modified: Option<SystemTime>,
    etag: Option<&str>,
) {
    if let Some(modified) = modified {
        insert_header_checked(response, LAST_MODIFIED, &httpdate::fmt_http_date(modified));
    }
    if let Some(etag) = etag {
        insert_header_checked(response, ETAG, etag);
    }
}

/// Inserts a header whose value is built at runtime. The values produced
/// here (mime strings, `bytes ...` ranges) are always valid; an invalid one
/// would only mean a missing header on the response, so it is logged rather
/// than panicked on.
fn insert_header_checked(
    response: &mut warp::reply::Response,
    name: warp::http::header::HeaderName,
    value: &str,
) {
    match HeaderValue::from_str(value) {
        Ok(header_value) => {
            response.headers_mut().insert(name, header_value);
        }
        Err(error) => {
            warn!(header = %name, value, error = %error, "Skipping a header value that failed validation");
        }
    }
}

/// Escapes the five HTML-special characters so untrusted names and paths are
/// inert in both element and attribute contexts. `&` is replaced first so the
/// entities produced by the other replacements are not escaped again.
fn html_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Percent-encodes one path segment for use inside an href attribute, so file
/// names containing `#`, `?`, quotes, or spaces produce working links.
fn encode_href_segment(segment: &str) -> String {
    utf8_percent_encode(segment, HREF_SEGMENT_ENCODE).to_string()
}

/// Collects directory entries, optionally including hidden files/directories.
///
/// Returns `(directories, files)` where directories are `(name, relative_path)` tuples
/// and files are `(name, relative_path, size)` tuples, both sorted alphabetically by name.
/// The name is the raw file name; the relative path appends the name to the request
/// path as a percent-encoded href segment.
async fn collect_directory_entries(
    dir_path: &Path,
    request_path: &str,
    serve_hidden: bool,
) -> std::io::Result<(Vec<DirEntry>, Vec<FileEntry>)> {
    let mut entries = tokio::fs::read_dir(dir_path).await?;

    let mut files = Vec::new();
    let mut directories = Vec::new();

    // An entry that fails mid-walk ends the walk with what was collected, so
    // one bad entry renders a partial listing rather than a 404 for the
    // whole directory. Only a directory that cannot be opened at all errors.
    loop {
        let entry = match entries.next_entry().await {
            Ok(Some(entry)) => entry,
            Ok(None) => break,
            Err(e) => {
                warn!(
                    "Directory listing truncated: reading an entry of [{}] failed: {}",
                    shown_path(dir_path),
                    e
                );
                break;
            }
        };
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();

        // Skip hidden files and directories unless explicitly enabled
        if !serve_hidden && file_name.starts_with('.') {
            continue;
        }

        let encoded_name = encode_href_segment(&file_name);
        let relative_path = if request_path.ends_with('/') || request_path.is_empty() {
            format!(
                "{}{}",
                if request_path == "/" {
                    ""
                } else {
                    request_path
                },
                encoded_name
            )
        } else {
            format!("{}/{}", request_path, encoded_name)
        };

        // tokio::fs::metadata follows symlinks, so a link to a directory
        // lists as a directory; an unreadable entry is listed as a
        // zero-sized file rather than dropped.
        match tokio::fs::metadata(&path).await {
            Ok(metadata) if metadata.is_dir() => directories.push((file_name, relative_path)),
            Ok(metadata) => files.push((file_name, relative_path, metadata.len())),
            Err(_) => files.push((file_name, relative_path, 0)),
        }
    }

    directories.sort_by(|a, b| a.0.cmp(&b.0));
    files.sort_by(|a, b| a.0.cmp(&b.0));

    Ok((directories, files))
}

async fn serve_directory_listing(
    dir_path: &Path,
    _root_path: &Path,
    request_path: &str,
    serve_hidden: bool,
) -> Result<warp::reply::Response, warp::Rejection> {
    // A browser reads a link that starts with `//` as the address of another
    // host, so every link is built from the path with one leading slash.
    let listed_path = format!("/{}", request_path.trim_start_matches('/'));

    let (directories, files) = collect_directory_entries(dir_path, &listed_path, serve_hidden)
        .await
        .map_err(|_| warp::reject::not_found())?;

    let html = render_directory_listing(&listed_path, &directories, &files);

    // The explicit length is what a HEAD response reports once its body is
    // stripped; hyper would otherwise see an empty body and claim 0.
    let content_length = html.len() as u64;
    let mut response =
        warp::reply::with_header(html, "content-type", "text/html; charset=utf-8").into_response();
    response
        .headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from(content_length));

    Ok(response)
}

/// Renders the directory-listing page. Every untrusted value (the request path
/// in the title and heading, entry names, and every href) is HTML-escaped
/// before interpolation. The page links the zip form of the listed directory,
/// and each subdirectory row links its own; entry paths arrive with their
/// segments already percent-encoded, so a `?` in a name cannot start the query.
/// The table is a GET form: each entry row carries a `pick` checkbox whose
/// value is the raw entry name (the browser form-encodes it on submit;
/// pre-encoding here would double-encode), and the submit button contributes
/// `download=zip`, so a submission with picks downloads exactly the selection
/// and one with nothing checked downloads the whole directory, same as the
/// header link. The select column's header holds a nameless select-all
/// checkbox driven by the page's one script: the script is a fixed string
/// with no interpolated values, so entry names can never reach a script
/// context, and the checkbox contributes no form field. It renders hidden
/// and only the script reveals it, so without JavaScript (or in an empty
/// directory) the dead control never shows.
fn render_directory_listing(
    request_path: &str,
    directories: &[DirEntry],
    files: &[FileEntry],
) -> String {
    let title = if request_path == "/" || request_path.is_empty() {
        "Index of /".to_string()
    } else {
        format!("Index of {}", html_escape(request_path))
    };

    let zip_href = if request_path.is_empty() {
        "/?download=zip".to_string()
    } else {
        format!("{}?download=zip", request_path)
    };

    let mut html = format!(
        r#"<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8">
    <title>{}</title>
    <style>
        body {{
            font-family: Arial, sans-serif;
            margin: 40px;
            background-color: #f5f5f5;
        }}
        .container {{
            background-color: white;
            padding: 20px;
            border-radius: 8px;
            box-shadow: 0 2px 4px rgba(0,0,0,0.1);
        }}
        h1 {{
            color: #333;
            border-bottom: 2px solid #ddd;
            padding-bottom: 10px;
        }}
        table {{
            width: 100%;
            border-collapse: collapse;
            margin-top: 20px;
        }}
        th, td {{
            padding: 12px;
            text-align: left;
            border-bottom: 1px solid #ddd;
        }}
        th {{
            background-color: #f8f9fa;
            font-weight: bold;
        }}
        tr:hover {{
            background-color: #f8f9fa;
        }}
        a {{
            color: #007bff;
            text-decoration: none;
        }}
        a:hover {{
            text-decoration: underline;
        }}
        .directory {{
            color: #6f42c1;
        }}
        .file {{
            color: #28a745;
        }}
        .size {{
            text-align: right;
            font-family: monospace;
        }}
        .download {{
            margin: 8px 0 0 0;
            font-size: 0.9em;
        }}
        .zip {{
            color: #6c757d;
        }}
        .select {{
            width: 1%;
        }}
        button.zip {{
            font: inherit;
            font-size: 0.9em;
            cursor: pointer;
        }}
        .media-preview {{
            margin-left: 8px;
            padding: 4px 10px;
            font: inherit;
            font-size: 0.85em;
            color: #007bff;
            background: transparent;
            border: 1px solid #007bff;
            border-radius: 4px;
            cursor: pointer;
        }}

        .media-preview:hover {{
            background: #007bff;
            color: white;
        }}

        #media-dialog::backdrop {{
            background: rgba(0, 0, 0, 0.75);
        }}
    </style>
</head>
<body>
    <div class="container">
        <h1>{}</h1>
        <p class="download"><a href="{}" class="zip">📦 Download this directory as .zip</a></p>
        <form method="get">
        <table>
            <thead>
                <tr>
                    <th class="select"><input type="checkbox" id="pick-all" title="Select all" hidden></th>
                    <th>Name</th>
                    <th>Type</th>
                    <th>Size</th>
                </tr>
            </thead>
            <tbody>"#,
        title,
        title,
        html_escape(&zip_href)
    );

    // Add a parent directory link if not at the root. The trailing slash a
    // browser normalizes onto directory URLs ("/sub/") is stripped first, so
    // the parent link goes up one level instead of back to the same page.
    if request_path != "/" && !request_path.is_empty() {
        let trimmed = request_path.trim_end_matches('/');
        let parent_path = match trimmed.rfind('/') {
            Some(0) | None => "/".to_string(),
            Some(idx) => trimmed[..idx].to_string(),
        };

        html.push_str(&format!(
            r#"<tr>
                <td></td>
                <td><a href="{}" class="directory">📁 ..</a></td>
                <td>Directory</td>
                <td>-</td>
            </tr>"#,
            html_escape(&parent_path)
        ));
    }

    // Add directories
    for (name, path) in directories {
        html.push_str(&format!(
            r#"<tr>
                <td class="select"><input type="checkbox" name="pick" value="{}"></td>
                <td><a href="{}" class="directory">📁 {}</a></td>
                <td>Directory</td>
                <td class="size"><a href="{}" class="zip">zip</a></td>
            </tr>"#,
            html_escape(name),
            html_escape(path),
            html_escape(name),
            html_escape(&format!("{}?download=zip", path))
        ));
    }

    // Add files
    for (name, path, size) in files {
        let size_str = format_file_size(*size);

        let type_cell = match media_kind(name) {
            Some(MediaKind::Video) => {
                r#"Video <button
                type="button"
                class="media-preview"
                data-media-kind="video"
                hidden>Preview</button>"#
            }
            Some(MediaKind::Audio) => {
                r#"Audio <button
                type="button"
                class="media-preview"
                data-media-kind="audio"
                hidden>Preview</button>"#
            }
            None => "File",
        };

        html.push_str(&format!(
            r#"<tr>
            <td class="select"><input type="checkbox" name="pick" value="{}"></td>
            <td><a href="{}" class="file">📄 {}</a></td>
            <td>{}</td>
            <td class="size">{}</td>
        </tr>"#,
            html_escape(name),
            html_escape(path),
            html_escape(name),
            type_cell,
            size_str
        ));
    }

    html.push_str(
        r##"        </tbody>
        </table>
        <p class="download"><button type="submit" name="download" value="zip" class="zip">📦 Download selected as .zip</button></p>
        </form>
    </div>
    <script>
        (function () {
            "use strict";
            var all = document.getElementById("pick-all");
            var picks = Array.prototype.slice.call(document.querySelectorAll('input[name="pick"]'));
            if (all === null || picks.length === 0) {
                return;
            }
            var sync = function () {
                var checked = picks.filter(function (pick) { return pick.checked; }).length;
                all.checked = checked === picks.length;
                all.indeterminate = checked > 0 && checked < picks.length;
            };
            all.hidden = false;
            all.addEventListener("change", function () {
                picks.forEach(function (pick) {
                    pick.checked = all.checked;
                });
                all.indeterminate = false;
            });
            picks.forEach(function (pick) {
                pick.addEventListener("change", sync);
            });
            sync();
        })();
 </script>

    <dialog id="media-dialog"
            aria-labelledby="media-title"
            style="
                width: min(900px, 90vw);
                max-height: 90vh;
                box-sizing: border-box;
                border: none;
                border-radius: 10px;
                padding: 20px;
                background: #18181b;
                color: #f4f4f5;
            ">

        <div style="
            display: flex;
            align-items: center;
            justify-content: space-between;
            gap: 16px;
            margin-bottom: 16px;
        ">
            <strong id="media-title"
                    style="overflow-wrap: anywhere;"></strong>

            <button id="media-close" type="button">
                Close
            </button>
        </div>

        <div id="media-player"></div>

        <p id="media-error"
           role="alert"
           style="color: #fca5a5;"
           hidden>
            This media file could not be played.
            Your browser may not support its format or codec.
        </p>

        <p style="margin-bottom: 0;">
            <a id="media-download"
               style="color: #93c5fd;"
               download>
                Download original file
            </a>
        </p>
    </dialog>

    <script>
    (function () {
        "use strict";

        const dialog = document.getElementById("media-dialog");
        const title = document.getElementById("media-title");
        const container = document.getElementById("media-player");
        const error = document.getElementById("media-error");
        const download = document.getElementById("media-download");
        const closeButton = document.getElementById("media-close");

        if (typeof dialog.showModal !== "function") {
            return;
        }

        let currentMedia = null;

        function releaseMedia() {
            if (currentMedia !== null) {
                const media = currentMedia;
                currentMedia = null;

                media.pause();
                media.removeAttribute("src");
                media.load();
                media.remove();
            }

            container.replaceChildren();
            download.removeAttribute("href");
            error.hidden = true;
            title.textContent = "";
        }

        function openPreview(url, filename, kind) {
            if (kind !== "video" && kind !== "audio") {
                return;
            }

            const mediaUrl = new URL(url, document.baseURI);

            if (mediaUrl.origin !== window.location.origin) {
                return;
            }

            releaseMedia();

            const media = document.createElement(kind);

            media.controls = true;
            media.preload = "metadata";
            media.style.width = "100%";

            if (kind === "video") {
                media.playsInline = true;
                media.style.maxHeight = "65vh";
                media.style.background = "#000";
                media.style.borderRadius = "6px";
            }

            media.addEventListener("error", function () {
                if (currentMedia === media && dialog.open) {
                    error.hidden = false;
                }
            });

            title.textContent = filename;
            download.href = mediaUrl.href;

            currentMedia = media;
            container.appendChild(media);

            dialog.showModal();
            media.src = mediaUrl.href;
        }

        document.querySelectorAll(".media-preview")
            .forEach(function (button) {
                const row = button.closest("tr");
                const link = row.querySelector("a.file");
                const pick = row.querySelector('input[name="pick"]');

                if (!link || !pick) {
                    return;
                }

                button.addEventListener("click", function () {
                    openPreview(
                        link.href,
                        pick.value,
                        button.dataset.mediaKind
                    );
                });

                button.hidden = false;
            });

        closeButton.addEventListener("click", function () {
            dialog.close();
        });

        dialog.addEventListener("close", function () {
            if (!dialog.open) {
                releaseMedia();
            }
        });
    })();
    </script>
</body>
</html>"##,
    );

    html
}

/// Whether `Path::join` on the root gives something other than a path below it
/// for this decoded path. A path with a prefix or a root (`C:\x`, `\x`)
/// replaces the root, and for a UNC path (`\\host\share`) the first look at the
/// file system contacts that host. On Windows a `:` after the first component
/// names a stream of a file, which no listing shows. `..` is not covered here:
/// it needs the canonical path.
fn leaves_the_root_on_join(relative_path: &str) -> bool {
    let has_prefix_or_root = Path::new(relative_path)
        .components()
        .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir));

    has_prefix_or_root || (cfg!(windows) && relative_path.contains(':'))
}

/// Returns `true` if any segment of the given relative path starts with a dot,
/// indicating a hidden file or directory. Segments split on both separators:
/// `PathBuf::join` honors `\` on Windows, so an encoded backslash in the URL
/// must not slip a dotted segment past this check.
fn contains_hidden_segment(path: &str) -> bool {
    path.split(['/', '\\']).any(|s| s.starts_with('.'))
}

pub(crate) fn format_file_size(size: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = size as f64;
    let mut unit_index = 0;

    while size >= 1024.0 && unit_index < UNITS.len() - 1 {
        size /= 1024.0;
        unit_index += 1;
    }

    if unit_index == 0 {
        format!("{} {}", size as u64, UNITS[unit_index])
    } else {
        format!("{:.1} {}", size, UNITS[unit_index])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn test_contains_hidden_segment_dotfile() {
        assert!(contains_hidden_segment(".hidden"));
    }

    #[test]
    fn test_contains_hidden_segment_nested_dotdir() {
        assert!(contains_hidden_segment("public/.secret/file.txt"));
    }

    #[test]
    fn test_contains_hidden_segment_dotdir_at_start() {
        assert!(contains_hidden_segment(".config/settings.json"));
    }

    #[test]
    fn test_contains_hidden_segment_normal_path() {
        assert!(!contains_hidden_segment("public/index.html"));
    }

    #[test]
    fn test_contains_hidden_segment_empty_path() {
        assert!(!contains_hidden_segment(""));
    }

    #[test]
    fn test_contains_hidden_segment_deep_nested() {
        assert!(contains_hidden_segment("a/b/c/.env"));
    }

    #[test]
    fn test_contains_hidden_segment_dot_in_filename() {
        assert!(!contains_hidden_segment("archive.tar.gz"));
    }

    #[test]
    fn test_format_file_size_bytes() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1023), "1023 B");
    }

    #[test]
    fn test_format_file_size_kilobytes() {
        assert_eq!(format_file_size(1024), "1.0 KB");
        assert_eq!(format_file_size(1536), "1.5 KB");
    }

    #[test]
    fn test_format_file_size_megabytes() {
        assert_eq!(format_file_size(1024 * 1024), "1.0 MB");
    }

    #[test]
    fn test_format_file_size_gigabytes() {
        assert_eq!(format_file_size(1024 * 1024 * 1024), "1.0 GB");
    }

    #[test]
    fn test_format_file_size_terabytes() {
        assert_eq!(format_file_size(1024u64 * 1024 * 1024 * 1024), "1.0 TB");
    }

    #[tokio::test]
    async fn test_handle_request_hidden_file_blocked_by_default() {
        let dir = tempdir().unwrap();
        let hidden_dir = dir.path().join(".secret");
        fs::create_dir(&hidden_dir).unwrap();
        fs::write(hidden_dir.join("data.txt"), "secret").unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/.secret/data.txt",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(result.is_err(), "hidden file should be blocked");
    }

    #[tokio::test]
    async fn test_handle_request_hidden_file_allowed_when_enabled() {
        let dir = tempdir().unwrap();
        let hidden_dir = dir.path().join(".secret");
        fs::create_dir(&hidden_dir).unwrap();
        fs::write(hidden_dir.join("data.txt"), "secret").unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/.secret/data.txt",
            warp::http::Method::GET,
            true,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(result.is_ok(), "hidden file should be served when enabled");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_handle_request_symlink_alias_of_hidden_dir_stays_blocked() {
        let dir = tempdir().unwrap();
        let hidden_dir = dir.path().join(".secret");
        fs::create_dir(&hidden_dir).unwrap();
        fs::write(hidden_dir.join("data.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(&hidden_dir, dir.path().join("alias")).unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/alias/data.txt",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(
            result.is_err(),
            "a symlink alias of a hidden directory should stay blocked"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_handle_request_symlink_alias_of_hidden_dir_served_when_enabled() {
        let dir = tempdir().unwrap();
        let hidden_dir = dir.path().join(".secret");
        fs::create_dir(&hidden_dir).unwrap();
        fs::write(hidden_dir.join("data.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(&hidden_dir, dir.path().join("alias")).unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/alias/data.txt",
            warp::http::Method::GET,
            true,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(
            result.is_ok(),
            "the alias should serve once hidden entries are enabled"
        );
    }

    #[tokio::test]
    async fn test_handle_request_serves_regular_file() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("hello.txt"), "hello world").unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/hello.txt",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(result.is_ok(), "regular file should be served");
    }

    #[tokio::test]
    async fn test_handle_request_rejects_non_get() {
        let dir = tempdir().unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/",
            warp::http::Method::POST,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(result.is_ok()); // Returns 405, not a rejection
        let response = result.unwrap();
        assert_eq!(response.status(), 405);
        assert_eq!(response.headers().get("allow").unwrap(), "GET, HEAD");
    }

    #[tokio::test]
    async fn test_collect_entries_hides_dotfiles_by_default() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("visible.txt"), "hi").unwrap();
        fs::write(dir.path().join(".hidden"), "secret").unwrap();
        fs::create_dir(dir.path().join(".secret_dir")).unwrap();
        fs::create_dir(dir.path().join("public_dir")).unwrap();

        let (dirs, files) = collect_directory_entries(dir.path(), "/", false)
            .await
            .unwrap();

        let file_names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
        let dir_names: Vec<&str> = dirs.iter().map(|d| d.0.as_str()).collect();

        assert!(file_names.contains(&"visible.txt"));
        assert!(!file_names.contains(&".hidden"));
        assert!(dir_names.contains(&"public_dir"));
        assert!(!dir_names.contains(&".secret_dir"));
    }

    #[tokio::test]
    async fn test_collect_entries_shows_dotfiles_when_enabled() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("visible.txt"), "hi").unwrap();
        fs::write(dir.path().join(".hidden"), "secret").unwrap();
        fs::create_dir(dir.path().join(".secret_dir")).unwrap();
        fs::create_dir(dir.path().join("public_dir")).unwrap();

        let (dirs, files) = collect_directory_entries(dir.path(), "/", true)
            .await
            .unwrap();

        let file_names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
        let dir_names: Vec<&str> = dirs.iter().map(|d| d.0.as_str()).collect();

        assert!(file_names.contains(&"visible.txt"));
        assert!(file_names.contains(&".hidden"));
        assert!(dir_names.contains(&"public_dir"));
        assert!(dir_names.contains(&".secret_dir"));
    }

    #[tokio::test]
    async fn test_collect_entries_sorted_alphabetically() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("zebra.txt"), "z").unwrap();
        fs::write(dir.path().join("apple.txt"), "a").unwrap();
        fs::create_dir(dir.path().join("beta")).unwrap();
        fs::create_dir(dir.path().join("alpha")).unwrap();

        let (dirs, files) = collect_directory_entries(dir.path(), "/", false)
            .await
            .unwrap();

        assert_eq!(dirs[0].0, "alpha");
        assert_eq!(dirs[1].0, "beta");
        assert_eq!(files[0].0, "apple.txt");
        assert_eq!(files[1].0, "zebra.txt");
    }

    #[tokio::test]
    async fn test_handle_request_rejects_path_traversal() {
        let parent = tempdir().unwrap();
        let root = parent.path().join("root");
        fs::create_dir(&root).unwrap();
        fs::write(parent.path().join("outside.txt"), "outside").unwrap();

        let result = handle_request(
            root,
            "/../outside.txt",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(
            result.is_err(),
            "traversal outside the root must be blocked"
        );
    }

    #[tokio::test]
    async fn test_handle_request_serves_index_html_for_directory() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("index.html"), "<h1>home</h1>").unwrap();
        fs::write(dir.path().join("other.txt"), "x").unwrap();

        let response = handle_request(
            dir.path().to_path_buf(),
            "/",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await
        .unwrap();

        assert_eq!(response.status(), 200);
        // serve_file sets the bare mime-guessed type; a generated directory
        // listing would carry the "; charset=utf-8" suffix instead.
        assert_eq!(response.headers().get("content-type").unwrap(), "text/html");
    }

    #[tokio::test]
    async fn test_handle_request_serves_file_with_hash_via_encoded_href() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a#b.txt"), "x").unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/a%23b.txt",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(result.is_ok(), "encoded hash link should resolve the file");
    }

    #[tokio::test]
    async fn test_collect_entries_percent_encodes_href_segments() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a#b.txt"), "x").unwrap();

        let (_, files) = collect_directory_entries(dir.path(), "/", false)
            .await
            .unwrap();

        assert_eq!(files[0].0, "a#b.txt");
        assert_eq!(files[0].1, "a%23b.txt");
    }

    #[test]
    fn hidden_segment_detected_across_both_separators() {
        assert!(contains_hidden_segment(".secret/data.txt"));
        assert!(contains_hidden_segment("sub/.secret/data.txt"));
        assert!(contains_hidden_segment("sub\\.secret\\data.txt"));
        assert!(!contains_hidden_segment("sub/visible.txt"));
    }

    #[tokio::test]
    async fn test_handle_request_blocks_hidden_file_via_backslash_segments() {
        let dir = tempdir().unwrap();
        let hidden_dir = dir.path().join(".secret");
        fs::create_dir(&hidden_dir).unwrap();
        fs::write(hidden_dir.join("data.txt"), "secret").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();

        let result = handle_request(
            dir.path().to_path_buf(),
            "/sub\\..\\.secret\\data.txt",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &QueryOptions::default(),
        )
        .await;

        assert!(
            result.is_err(),
            "backslash segments must not reach the hidden file"
        );
    }

    #[cfg(windows)]
    #[test]
    fn paths_with_a_prefix_a_root_or_a_stream_name_leave_the_root() {
        for path in [
            r"\\host\share\x",
            r"\/host\share\x",
            r"\\?\C:\x",
            r"\x",
            "C:foo",
            "C:/foo",
            "a.txt:s",
            "sub/a.txt:s",
        ] {
            assert!(leaves_the_root_on_join(path), "{path}");
        }
    }

    #[test]
    fn plain_relative_paths_stay_below_the_root() {
        for path in ["", "a.txt", "sub/a b.txt", "sub/", "../outside.txt"] {
            assert!(!leaves_the_root_on_join(path), "{path}");
        }
    }

    #[test]
    fn parent_link_goes_up_one_level_despite_trailing_slash() {
        let html = render_directory_listing("/sub/", &[], &[]);

        assert!(html.contains(r#"<a href="/" class="directory">📁 ..</a>"#));
    }

    #[test]
    fn parent_link_from_nested_path_points_to_parent() {
        let html = render_directory_listing("/a/b", &[], &[]);

        assert!(html.contains(r#"<a href="/a" class="directory">📁 ..</a>"#));
    }

    #[test]
    fn test_encode_href_segment_encodes_hash_and_question_mark() {
        assert_eq!(encode_href_segment("a#b.txt"), "a%23b.txt");
        assert_eq!(encode_href_segment("a?b.txt"), "a%3Fb.txt");
    }

    #[test]
    fn test_encode_href_segment_encodes_quotes_space_and_percent() {
        assert_eq!(encode_href_segment(r#"a"b"#), "a%22b");
        assert_eq!(encode_href_segment("a'b c"), "a%27b%20c");
        assert_eq!(encode_href_segment("100%.txt"), "100%25.txt");
    }

    #[test]
    fn encode_href_segment_leaves_no_scheme_and_no_backslash() {
        assert_eq!(encode_href_segment("backup:2026.txt"), "backup%3A2026.txt");
        assert_eq!(
            encode_href_segment("javascript:alert(1)"),
            "javascript%3Aalert(1)"
        );
        assert_eq!(encode_href_segment(r"a\b.txt"), "a%5Cb.txt");
    }

    #[test]
    fn test_render_listing_escapes_element_context() {
        let files = vec![(
            "<script>alert(1)</script>.txt".to_string(),
            "/%3Cscript%3Ealert(1)%3C/script%3E.txt".to_string(),
            3,
        )];

        let html = render_directory_listing("/", &[], &files);

        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;.txt"));
        // The page carries its own static script tag; the injected name must
        // never appear as live markup.
        assert!(!html.contains("<script>alert(1)</script>"));
    }

    #[test]
    fn test_render_listing_escapes_attribute_context() {
        let name = r#"x" onmouseover="x"#;
        let files = vec![(name.to_string(), format!("/{}", name), 1)];

        let html = render_directory_listing("/", &[], &files);

        assert!(html.contains("x&quot; onmouseover=&quot;x"));
        assert!(!html.contains(r#"" onmouseover=""#));
    }

    #[test]
    fn test_render_listing_escapes_title_and_heading() {
        let html = render_directory_listing("/<script>x</script>", &[], &[]);

        assert!(html.contains("Index of /&lt;script&gt;x&lt;/script&gt;"));
        assert!(!html.contains("<script>x</script>"));
    }

    #[test]
    fn test_render_listing_escapes_parent_href() {
        let html = render_directory_listing(r#"/a"b/c"#, &[], &[]);

        assert!(html.contains(r#"href="/a&quot;b""#));
        assert!(!html.contains(r#"href="/a"b""#));
    }

    #[test]
    fn test_render_listing_uses_emoji_markers() {
        let dirs = vec![("sub".to_string(), "/sub".to_string())];
        let files = vec![("f.txt".to_string(), "/f.txt".to_string(), 1)];

        let root_html = render_directory_listing("/", &dirs, &files);
        assert!(root_html.contains("📁 sub"));
        assert!(root_html.contains("📄 f.txt"));
        assert!(!root_html.contains("📁 .."), "the root has no parent link");

        let nested_html = render_directory_listing("/sub", &[], &[]);
        assert!(nested_html.contains("📁 .."));
    }

    #[test]
    fn test_render_listing_links_zip_downloads() {
        let dirs = vec![("sub".to_string(), "/sub".to_string())];

        let root_html = render_directory_listing("/", &dirs, &[]);
        assert!(
            root_html.contains(r#"href="/?download=zip""#),
            "the listed directory gets its own download link"
        );
        assert!(
            root_html.contains(r#"href="/sub?download=zip""#),
            "each subdirectory row gets a zip link"
        );

        let nested_html = render_directory_listing("/sub/", &[], &[]);
        assert!(nested_html.contains(r#"href="/sub/?download=zip""#));
    }

    #[test]
    fn test_render_listing_zip_link_keeps_encoded_question_mark_inert() {
        // The entry path arrives with its segments already percent-encoded, so
        // a `?` in a directory name must not become the query separator.
        let dirs = vec![("a?b".to_string(), "/a%3Fb".to_string())];

        let html = render_directory_listing("/", &dirs, &[]);

        assert!(html.contains(r#"href="/a%3Fb?download=zip""#));
    }

    async fn body_bytes(response: warp::reply::Response) -> Vec<u8> {
        use http_body_util::BodyExt;
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec()
    }

    fn range_of(range: &str) -> RequestHeaders<'_> {
        RequestHeaders {
            range: Some(range),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn serve_file_without_range_streams_the_whole_file_with_headers() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();

        let response = serve_file(&path, RequestHeaders::default()).await.unwrap();

        assert_eq!(response.status(), 200);
        assert_eq!(response.headers().get("accept-ranges").unwrap(), "bytes");
        assert_eq!(response.headers().get("content-length").unwrap(), "10");
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "text/plain"
        );
        assert!(response.headers().contains_key("etag"));
        assert!(response.headers().contains_key("last-modified"));
        assert_eq!(body_bytes(response).await, b"0123456789");
    }

    #[tokio::test]
    async fn serve_file_with_range_answers_206_with_the_requested_bytes() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();

        let response = serve_file(&path, range_of("bytes=2-5")).await.unwrap();

        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers().get("content-range").unwrap(),
            "bytes 2-5/10"
        );
        assert_eq!(response.headers().get("content-length").unwrap(), "4");
        assert_eq!(response.headers().get("accept-ranges").unwrap(), "bytes");
        assert_eq!(body_bytes(response).await, b"2345");
    }

    #[tokio::test]
    async fn serve_file_open_failure_maps_to_not_found() {
        let dir = tempdir().unwrap();
        let missing = dir.path().join("gone.txt");

        let result = serve_file(&missing, RequestHeaders::default()).await;

        assert!(result.is_err(), "an unopenable path must reject as 404");
    }

    #[tokio::test]
    async fn serve_file_with_unsatisfiable_range_answers_416() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();

        let response = serve_file(&path, range_of("bytes=999-")).await.unwrap();

        assert_eq!(response.status(), 416);
        assert_eq!(
            response.headers().get("content-range").unwrap(),
            "bytes */10"
        );
    }

    #[tokio::test]
    async fn serve_file_with_stale_if_range_serves_the_whole_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();

        let headers = RequestHeaders {
            range: Some("bytes=2-5"),
            if_range: Some("\"deadbeef.0-a\""),
            ..Default::default()
        };
        let response = serve_file(&path, headers).await.unwrap();

        assert_eq!(response.status(), 200);
        assert_eq!(response.headers().get("content-length").unwrap(), "10");
        assert_eq!(body_bytes(response).await, b"0123456789");
    }

    #[tokio::test]
    async fn serve_file_with_current_if_range_keeps_the_206() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();

        let first = serve_file(&path, RequestHeaders::default()).await.unwrap();
        let etag = first
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();

        let headers = RequestHeaders {
            range: Some("bytes=2-5"),
            if_range: Some(&etag),
            ..Default::default()
        };
        let response = serve_file(&path, headers).await.unwrap();

        assert_eq!(response.status(), 206);
        assert_eq!(body_bytes(response).await, b"2345");
    }

    async fn etag_of(path: &Path) -> String {
        let response = serve_file(path, RequestHeaders::default()).await.unwrap();
        response
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string()
    }

    #[tokio::test]
    async fn serve_file_with_current_if_none_match_answers_304() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();
        let etag = etag_of(&path).await;

        let headers = RequestHeaders {
            if_none_match: Some(&etag),
            ..Default::default()
        };
        let response = serve_file(&path, headers).await.unwrap();

        assert_eq!(response.status(), 304);
        assert_eq!(response.headers().get("etag").unwrap(), etag.as_str());
        assert!(response.headers().contains_key("last-modified"));
        assert!(body_bytes(response).await.is_empty());
    }

    #[tokio::test]
    async fn serve_file_range_with_current_if_none_match_answers_304_not_206() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();
        let etag = etag_of(&path).await;

        let headers = RequestHeaders {
            range: Some("bytes=2-5"),
            if_none_match: Some(&etag),
            ..Default::default()
        };
        let response = serve_file(&path, headers).await.unwrap();

        assert_eq!(response.status(), 304);
        assert!(response.headers().get("content-range").is_none());
        assert!(body_bytes(response).await.is_empty());
    }

    #[tokio::test]
    async fn serve_file_with_stale_if_none_match_keeps_the_206() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("data.txt");
        fs::write(&path, "0123456789").unwrap();

        let headers = RequestHeaders {
            range: Some("bytes=2-5"),
            if_none_match: Some("\"deadbeef.0-a\""),
            ..Default::default()
        };
        let response = serve_file(&path, headers).await.unwrap();

        assert_eq!(response.status(), 206);
        assert_eq!(body_bytes(response).await, b"2345");
    }

    #[tokio::test]
    async fn download_zip_query_beats_the_index_file() {
        let _lock = crate::zip_stream::ZIP_TEST_LOCK.lock().await;
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("index.html"), "<h1>home</h1>").unwrap();

        let query = QueryOptions {
            download: Some("zip".to_string()),
            ..Default::default()
        };
        let response = handle_request(
            dir.path().to_path_buf(),
            "/",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &query,
        )
        .await
        .unwrap();

        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/zip"
        );
        // Drain the body so the builder task shuts down cleanly.
        let _ = body_bytes(response).await;
    }

    #[tokio::test]
    async fn download_zip_on_a_hidden_dir_stays_blocked() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".secret")).unwrap();

        let query = QueryOptions {
            download: Some("zip".to_string()),
            ..Default::default()
        };
        let result = handle_request(
            dir.path().to_path_buf(),
            "/.secret",
            warp::http::Method::GET,
            false,
            RequestHeaders::default(),
            &query,
        )
        .await;

        assert!(result.is_err(), "hidden dir must not be downloadable");
    }

    // The tests below drive the composed route through warp::test, pinning
    // the filter wiring (headers, query, method dispatch) that the
    // handler-level tests above bypass.

    fn routes_for(
        dir: &Path,
    ) -> impl Filter<Extract = (warp::reply::Response,), Error = warp::Rejection>
    + Clone
    + Send
    + Sync
    + 'static
    + use<> {
        build_routes(dir.to_path_buf(), false)
    }

    #[tokio::test]
    async fn route_get_without_query_string_serves_the_file() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("hello.txt"), "hello world").unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/hello.txt")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        assert_eq!(response.body().as_ref(), b"hello world");
    }

    async fn get(dir: &Path, path: &str) -> warp::http::Response<impl AsRef<[u8]> + use<>> {
        warp::test::request()
            .path(path)
            .reply(&routes_for(dir))
            .await
    }

    /// A folder with one file, whose own path holds no hidden segment.
    #[cfg(windows)]
    fn visible_tempdir_with_a_txt() -> tempfile::TempDir {
        let dir = tempfile::Builder::new().prefix("https").tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        dir
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn route_absolute_path_of_a_file_inside_the_root_is_404() {
        let dir = visible_tempdir_with_a_txt();
        let absolute = dir.path().join("a.txt").display().to_string();

        for separator in ["/", "%5C"] {
            let path = format!("/{}", absolute.replace('\\', separator));
            assert_eq!(get(dir.path(), &path).await.status(), 404, "{path}");
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn route_named_stream_of_a_file_is_404() {
        let dir = visible_tempdir_with_a_txt();
        fs::write(dir.path().join("a.txt:note"), "hidden note").unwrap();

        assert_eq!(get(dir.path(), "/a.txt:note").await.status(), 404);
        assert_eq!(get(dir.path(), "/a.txt%3Anote").await.status(), 404);
        assert_eq!(get(dir.path(), "/a.txt").await.status(), 200);
    }

    fn dir_with_an_index_in(sub: &str) -> tempfile::TempDir {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(sub)).unwrap();
        fs::write(dir.path().join(sub).join("index.html"), "<h1>sub</h1>").unwrap();
        dir
    }

    #[tokio::test]
    async fn route_folder_with_an_index_redirects_to_its_trailing_slash() {
        let dir = dir_with_an_index_in("host/sub");

        for (path, location) in [
            ("/host/sub", "./sub/"),
            ("/host/sub?x=1&y=a%20b", "./sub/?x=1&y=a%20b"),
            ("//host/sub", "./sub/"),
            ("/host/s%75b", "./s%75b/"),
        ] {
            let response = get(dir.path(), path).await;

            assert_eq!(response.status(), 307, "{path}");
            assert_eq!(response.headers()["location"], location, "{path}");
            assert!(response.body().as_ref().is_empty(), "{path}");
        }
    }

    #[tokio::test]
    async fn route_listing_behind_extra_leading_slashes_links_only_to_this_server() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join("sub/deep")).unwrap();
        fs::write(dir.path().join("sub/deep/a.txt"), "alpha").unwrap();

        for (path, title, links) in [
            ("//", "/", vec!["/?download=zip", "sub", "sub?download=zip"]),
            (
                "//sub",
                "/sub",
                vec!["/sub?download=zip", "/", "/sub/deep?download=zip"],
            ),
            (
                "///sub/deep/",
                "/sub/deep/",
                vec!["/sub/deep/?download=zip", "/sub", "/sub/deep/a.txt"],
            ),
        ] {
            let response = get(dir.path(), path).await;
            let html = String::from_utf8_lossy(response.body().as_ref()).into_owned();

            assert_eq!(response.status(), 200, "{path}");
            assert!(!html.contains(r#"href="//"#), "{path}");
            assert!(
                html.contains(&format!("<h1>Index of {title}</h1>")),
                "{path}"
            );
            for link in links {
                assert!(
                    html.contains(&format!(r#"href="{link}""#)),
                    "{path}: {link}"
                );
            }
        }
    }

    #[tokio::test]
    async fn access_log_leaves_every_answer_as_the_route_gives_it() {
        let dir = dir_with_an_index_in("sub");
        fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        let unlogged = routes_for(dir.path());
        let logged = with_access_log(routes_for(dir.path()));
        let non_utf8 = HeaderValue::from_bytes(b"\xFF").unwrap();
        let plain = HeaderValue::from_static("bytes=0-1");

        for (method, path, range, status) in [
            ("GET", "/a.txt", &plain, 206),
            ("HEAD", "/a.txt", &plain, 206),
            ("GET", "/sub", &plain, 307),
            ("GET", "/none", &plain, 404),
            ("GET", "/a.txt", &non_utf8, 400),
            ("POST", "/a.txt", &plain, 405),
        ] {
            let request = || {
                warp::test::request()
                    .method(method)
                    .path(path)
                    .header("range", range)
            };
            let expected = request().reply(&unlogged).await;
            let actual = request().reply(&logged).await;

            assert_eq!(actual.status(), status, "{method} {path}");
            assert_eq!(actual.status(), expected.status(), "{method} {path}");
            assert_eq!(actual.headers(), expected.headers(), "{method} {path}");
            assert_eq!(actual.body(), expected.body(), "{method} {path}");
        }
    }

    #[tokio::test]
    async fn route_redirect_encodes_a_raw_non_ascii_path() {
        let dir = dir_with_an_index_in("café");

        let response = get(dir.path(), "/café").await;

        assert_eq!(response.status(), 307);
        assert_eq!(response.headers()["location"], "./caf%C3%A9/");
    }

    #[tokio::test]
    async fn route_index_answers_without_a_redirect_at_a_trailing_slash() {
        let dir = dir_with_an_index_in("sub");
        fs::write(dir.path().join("index.html"), "<h1>home</h1>").unwrap();

        for (path, body) in [
            ("/", "<h1>home</h1>"),
            ("/sub/", "<h1>sub</h1>"),
            ("/sub/?x=1", "<h1>sub</h1>"),
        ] {
            let response = get(dir.path(), path).await;

            assert_eq!(response.status(), 200, "{path}");
            assert_eq!(response.body().as_ref(), body.as_bytes(), "{path}");
        }
    }

    #[tokio::test]
    async fn route_folder_without_an_index_lists_without_a_redirect() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();

        assert_eq!(get(dir.path(), "/sub").await.status(), 200);
    }

    #[tokio::test]
    async fn route_zip_of_a_folder_with_an_index_does_not_redirect() {
        let _lock = crate::zip_stream::ZIP_TEST_LOCK.lock().await;
        let dir = dir_with_an_index_in("sub");

        let response = get(dir.path(), "/sub?download=zip").await;

        assert_eq!(response.status(), 200);
        assert_eq!(
            zip_entry_names(response.body().as_ref()),
            vec!["index.html"]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn route_index_that_links_outside_the_root_is_not_served() {
        let outside = tempdir().unwrap();
        fs::write(outside.path().join("private.txt"), "private").unwrap();
        let dir = tempdir().unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("private.txt"),
            dir.path().join("index.html"),
        )
        .unwrap();

        let listing = get(dir.path(), "/").await;
        assert_eq!(listing.status(), 200);
        assert!(String::from_utf8_lossy(listing.body().as_ref()).contains("Index of /"));

        fs::write(dir.path().join("index.htm"), "second").unwrap();
        assert_eq!(get(dir.path(), "/").await.body().as_ref(), b"second");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn route_index_that_links_to_a_hidden_file_needs_the_hidden_flag() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".secret"), "secret").unwrap();
        std::os::unix::fs::symlink(dir.path().join(".secret"), dir.path().join("index.html"))
            .unwrap();

        let listing = get(dir.path(), "/").await;
        assert!(String::from_utf8_lossy(listing.body().as_ref()).contains("Index of /"));

        let shown = warp::test::request()
            .path("/")
            .reply(&build_routes(dir.path().to_path_buf(), true))
            .await;
        assert_eq!(shown.body().as_ref(), b"secret");
    }

    #[tokio::test]
    async fn route_pre_epoch_mtime_serves_200_without_validators() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("old.txt");
        fs::write(&path, "ancient").unwrap();
        let pre_epoch = std::time::UNIX_EPOCH - std::time::Duration::from_secs(1_000);
        fs::set_times(&path, std::fs::FileTimes::new().set_modified(pre_epoch)).unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/old.txt")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        assert_eq!(response.body().as_ref(), b"ancient");
        assert!(
            response.headers().get("etag").is_none(),
            "a pre-epoch mtime cannot produce a validator"
        );
        assert!(response.headers().get("last-modified").is_none());
    }

    #[tokio::test]
    async fn route_range_request_answers_206_with_the_slice() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .header("range", "bytes=2-5")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers().get("content-range").unwrap(),
            "bytes 2-5/10"
        );
        assert_eq!(response.body().as_ref(), b"2345");
    }

    #[tokio::test]
    async fn route_head_matches_get_headers_with_an_empty_body() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();
        let routes = routes_for(dir.path());

        let get = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .reply(&routes)
            .await;
        let head = warp::test::request()
            .method("HEAD")
            .path("/data.txt")
            .reply(&routes)
            .await;

        assert_eq!(head.status(), 200);
        assert!(head.body().is_empty());
        for name in [
            "content-length",
            "content-type",
            "accept-ranges",
            "etag",
            "last-modified",
        ] {
            assert_eq!(head.headers().get(name), get.headers().get(name), "{name}");
        }
    }

    #[tokio::test]
    async fn route_head_with_range_reports_206_without_a_body() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();

        let response = warp::test::request()
            .method("HEAD")
            .path("/data.txt")
            .header("range", "bytes=2-5")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 206);
        assert_eq!(
            response.headers().get("content-range").unwrap(),
            "bytes 2-5/10"
        );
        assert!(response.body().is_empty());
    }

    #[tokio::test]
    async fn route_post_answers_405_with_allow() {
        let dir = tempdir().unwrap();

        let response = warp::test::request()
            .method("POST")
            .path("/")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 405);
        assert_eq!(response.headers().get("allow").unwrap(), "GET, HEAD");
    }

    #[tokio::test]
    async fn route_if_range_with_current_etag_keeps_the_206() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();
        let routes = routes_for(dir.path());

        let first = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .reply(&routes)
            .await;
        let etag = first
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();

        let response = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .header("range", "bytes=2-5")
            .header("if-range", &etag)
            .reply(&routes)
            .await;

        assert_eq!(response.status(), 206);
        assert_eq!(response.body().as_ref(), b"2345");
    }

    #[tokio::test]
    async fn route_if_range_with_stale_validator_downgrades_to_200() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .header("range", "bytes=2-5")
            .header("if-range", "\"deadbeef.0-a\"")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        assert_eq!(response.body().as_ref(), b"0123456789");
    }

    #[tokio::test]
    async fn route_get_with_current_etag_answers_304() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();
        let routes = routes_for(dir.path());

        let first = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .reply(&routes)
            .await;
        let etag = first
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();

        let response = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .header("if-none-match", &etag)
            .reply(&routes)
            .await;

        assert_eq!(response.status(), 304);
        assert!(response.body().is_empty());
        assert_eq!(response.headers().get("etag").unwrap(), etag.as_str());
    }

    #[tokio::test]
    async fn route_weak_if_none_match_answers_304_with_the_server_etag() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();
        let routes = routes_for(dir.path());

        let first = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .reply(&routes)
            .await;
        let etag = first
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();

        let response = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .header("if-none-match", format!("W/{etag}"))
            .reply(&routes)
            .await;

        assert_eq!(response.status(), 304);
        // The 304 echoes the server's strong tag, never the client's bytes.
        assert_eq!(response.headers().get("etag").unwrap(), etag.as_str());
    }

    #[tokio::test]
    async fn route_get_with_current_last_modified_answers_304() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();
        let routes = routes_for(dir.path());

        let first = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .reply(&routes)
            .await;
        let last_modified = first
            .headers()
            .get("last-modified")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();

        let response = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .header("if-modified-since", &last_modified)
            .reply(&routes)
            .await;

        assert_eq!(response.status(), 304);
        assert!(response.body().is_empty());
        assert_eq!(
            response.headers().get("last-modified").unwrap(),
            last_modified.as_str()
        );
    }

    #[tokio::test]
    async fn route_head_with_current_etag_answers_304() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();
        let routes = routes_for(dir.path());

        let first = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .reply(&routes)
            .await;
        let etag = first
            .headers()
            .get("etag")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();

        let response = warp::test::request()
            .method("HEAD")
            .path("/data.txt")
            .header("if-none-match", &etag)
            .reply(&routes)
            .await;

        assert_eq!(response.status(), 304);
        assert!(response.body().is_empty());
    }

    #[tokio::test]
    async fn route_garbage_if_modified_since_serves_the_full_file() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data.txt"), "0123456789").unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/data.txt")
            .header("if-modified-since", "not-a-date")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        assert_eq!(response.body().as_ref(), b"0123456789");
    }

    #[tokio::test]
    async fn route_head_on_hidden_path_stays_404() {
        let dir = tempdir().unwrap();
        let hidden_dir = dir.path().join(".secret");
        fs::create_dir(&hidden_dir).unwrap();
        fs::write(hidden_dir.join("data.txt"), "secret").unwrap();

        let response = warp::test::request()
            .method("HEAD")
            .path("/.secret/data.txt")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn route_head_traversal_stays_404() {
        let parent = tempdir().unwrap();
        let root = parent.path().join("root");
        fs::create_dir(&root).unwrap();
        fs::write(parent.path().join("outside.txt"), "outside").unwrap();

        let response = warp::test::request()
            .method("HEAD")
            .path("/../outside.txt")
            .reply(&routes_for(&root))
            .await;

        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn route_head_on_hidden_zip_stays_404() {
        let dir = tempdir().unwrap();
        fs::create_dir(dir.path().join(".secret")).unwrap();

        let response = warp::test::request()
            .method("HEAD")
            .path("/.secret?download=zip")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 404);
    }

    #[tokio::test]
    async fn route_get_zip_streams_an_archive() {
        let _lock = crate::zip_stream::ZIP_TEST_LOCK.lock().await;
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "alpha").unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/?download=zip")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/zip"
        );
        assert!(!response.body().is_empty());
    }

    #[tokio::test]
    async fn route_head_zip_answers_headers_without_building() {
        let _lock = crate::zip_stream::ZIP_TEST_LOCK.lock().await;
        let dir = tempdir().unwrap();
        let routes = routes_for(dir.path());

        // The GET here is only the header-parity baseline; HEAD itself must
        // not take a build slot, which the unit test on serve_directory_zip
        // pins by running without the lock.
        let get = warp::test::request()
            .method("GET")
            .path("/?download=zip")
            .reply(&routes)
            .await;
        let head = warp::test::request()
            .method("HEAD")
            .path("/?download=zip")
            .reply(&routes)
            .await;

        assert_eq!(head.status(), 200);
        for name in ["content-type", "content-disposition"] {
            assert_eq!(head.headers().get(name), get.headers().get(name), "{name}");
        }
        assert!(head.body().is_empty());
    }

    #[tokio::test]
    async fn route_directory_listing_carries_content_length_for_get_and_head() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("file.txt"), "x").unwrap();
        let routes = routes_for(dir.path());

        let get = warp::test::request()
            .method("GET")
            .path("/")
            .reply(&routes)
            .await;
        let head = warp::test::request()
            .method("HEAD")
            .path("/")
            .reply(&routes)
            .await;

        let content_length = get
            .headers()
            .get("content-length")
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert_eq!(content_length, get.body().len().to_string());
        assert_eq!(
            head.headers().get("content-length").unwrap(),
            &content_length
        );
        assert!(head.body().is_empty());
    }

    // Selection downloads: query parsing, pick validation, markup, and the
    // composed route.

    fn zip_entry_names(bytes: &[u8]) -> Vec<String> {
        let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
        archive
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect()
    }

    #[test]
    fn parse_query_collects_repeated_picks_in_order() {
        let query = parse_query("download=zip&pick=a.txt&pick=sub&pick=b%20c").unwrap();

        assert_eq!(query.download.as_deref(), Some("zip"));
        assert_eq!(query.picks, vec!["a.txt", "sub", "b c"]);
    }

    #[test]
    fn parse_query_download_keeps_the_last_occurrence() {
        let query = parse_query("download=tar&download=zip").unwrap();

        assert_eq!(query.download.as_deref(), Some("zip"));
    }

    #[test]
    fn parse_query_matches_warps_decoder_semantics() {
        // A bare key maps to an empty value.
        let query = parse_query("download").unwrap();
        assert_eq!(query.download.as_deref(), Some(""));

        // A plus decodes to a space; %2B decodes to a literal plus.
        let query = parse_query("pick=a+b&pick=a%2Bb").unwrap();
        assert_eq!(query.picks, vec!["a b", "a+b"]);

        // The decoder passes malformed escapes through literally and decodes
        // invalid UTF-8 lossily; neither rejects.
        assert!(parse_query("junk=%zz").is_ok());
        assert!(parse_query("junk=%FF").is_ok());

        // Unknown keys are ignored, and stay in the raw query.
        assert_eq!(
            parse_query("foo=bar").unwrap(),
            QueryOptions {
                raw: "foo=bar".to_string(),
                ..Default::default()
            }
        );
    }

    #[test]
    fn resolve_pick_rejects_malformed_names() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let listed = dir.path().canonicalize().unwrap();

        for pick in ["", ".", "..", "a/b", "a\\b", "../a.txt", "/etc/hosts"] {
            assert!(
                resolve_pick(&listed, pick, true).is_none(),
                "pick {pick:?} must be rejected"
            );
        }
    }

    #[test]
    fn resolve_pick_screens_hidden_names_by_flag() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".hidden"), "h").unwrap();
        let listed = dir.path().canonicalize().unwrap();

        assert!(resolve_pick(&listed, ".hidden", false).is_none());
        assert!(resolve_pick(&listed, ".hidden", true).is_some());
    }

    #[test]
    fn resolve_pick_requires_existence_and_returns_canonical_paths() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let listed = dir.path().canonicalize().unwrap();

        assert_eq!(
            resolve_pick(&listed, "a.txt", false),
            Some(listed.join("a.txt"))
        );
        assert!(resolve_pick(&listed, "missing.txt", false).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn resolve_pick_rejects_drive_relative_names() {
        let dir = tempdir().unwrap();
        let listed = dir.path().canonicalize().unwrap();

        assert!(resolve_pick(&listed, "C:name.txt", false).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn resolve_pick_rejects_the_named_stream_of_a_file() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        fs::write(dir.path().join("a.txt:note"), "hidden note").unwrap();
        let listed = dir.path().canonicalize().unwrap();

        assert!(resolve_pick(&listed, "a.txt:note", false).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn resolve_pick_rejects_symlinks() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("real.txt"), "r").unwrap();
        std::os::unix::fs::symlink(dir.path().join("real.txt"), dir.path().join("link.txt"))
            .unwrap();
        let listed = dir.path().canonicalize().unwrap();

        assert!(resolve_pick(&listed, "link.txt", false).is_none());
        assert!(resolve_pick(&listed, "real.txt", false).is_some());
    }

    #[test]
    fn validate_picks_dedupes_and_caps() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let listed = dir.path().canonicalize().unwrap();

        let picks = vec!["a.txt".to_string(), "a.txt".to_string()];
        let roots = validate_picks(&listed, &picks, false).unwrap();
        assert_eq!(roots, vec![listed.join("a.txt")]);

        let too_many: Vec<String> = (0..=MAX_PICKS).map(|i| format!("f{i}")).collect();
        assert!(validate_picks(&listed, &too_many, false).is_err());
    }

    #[test]
    fn validate_picks_fails_whole_on_any_invalid_pick() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let listed = dir.path().canonicalize().unwrap();

        let picks = vec!["a.txt".to_string(), "missing.txt".to_string()];
        assert!(validate_picks(&listed, &picks, false).is_err());
    }

    #[test]
    fn test_render_listing_form_carries_pick_checkboxes() {
        let dirs = vec![("sub".to_string(), "/sub".to_string())];
        let files = vec![("f.txt".to_string(), "/f.txt".to_string(), 1)];

        let html = render_directory_listing("/sub", &dirs, &files);

        assert!(html.contains(r#"<form method="get">"#));
        assert!(html.contains(r#"<input type="checkbox" name="pick" value="sub">"#));
        assert!(html.contains(r#"<input type="checkbox" name="pick" value="f.txt">"#));
        assert!(html.contains(r#"<button type="submit" name="download" value="zip""#));
        // Two entries, two pick checkboxes: the parent ".." row is not
        // selectable, and the select-all control is not a pick.
        assert_eq!(
            html.matches(r#"<input type="checkbox" name="pick""#)
                .count(),
            2
        );
    }

    #[test]
    fn test_render_listing_select_all_is_nameless_hidden_and_static() {
        let files = vec![(r#"a"b&c.txt"#.to_string(), "/a%22b%26c.txt".to_string(), 1)];
        let html = render_directory_listing("/", &[], &files);

        // Nameless, so it can never submit as a form field; hidden until the
        // script reveals it, so without JavaScript it never shows.
        assert!(html.contains(
            r#"<th class="select"><input type="checkbox" id="pick-all" title="Select all" hidden></th>"#
        ));

        // The page's one script is a fixed string: a listing with different
        // (hostile) entry names renders byte-identical script content, so no
        // entry name can reach a script context.
        let script_of = |page: &str| {
            let start = page.find("<script>").unwrap();
            let end = page.find("</script>").unwrap();
            page[start..end].to_string()
        };
        let dirs = vec![(r#"<sub>'"x"#.to_string(), "/%3Csub%3E'%22x".to_string())];
        let other = render_directory_listing("/nested", &dirs, &[]);
        assert_eq!(script_of(&html), script_of(&other));
        assert_eq!(html.matches("<script>").count(), 2);
    }

    #[test]
    fn test_render_listing_escapes_checkbox_values_without_preencoding() {
        let name = r#"a"b&c.txt"#;
        let files = vec![(name.to_string(), "/a%22b&c.txt".to_string(), 1)];

        let html = render_directory_listing("/", &[], &files);

        // The value is the raw name, attribute-escaped; the browser
        // form-encodes it on submit, so pre-encoding would double-encode.
        assert!(html.contains(r#"value="a&quot;b&amp;c.txt""#));
        assert!(!html.contains(r#"value="a"b"#));
    }

    #[tokio::test]
    async fn route_selection_zip_archives_exactly_the_picks() {
        let _lock = crate::zip_stream::ZIP_TEST_LOCK.lock().await;
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("picked.txt"), "p").unwrap();
        fs::write(dir.path().join("unpicked.txt"), "u").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub").join("inner.txt"), "i").unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/?download=zip&pick=picked.txt&pick=sub")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        let disposition = response
            .headers()
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(disposition.contains("-selection.zip"));
        let mut names = zip_entry_names(response.body());
        names.sort();
        assert_eq!(names, vec!["picked.txt", "sub/inner.txt"]);
    }

    #[tokio::test]
    async fn route_selection_round_trips_special_characters_in_names() {
        let _lock = crate::zip_stream::ZIP_TEST_LOCK.lock().await;
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a&b c.txt"), "x").unwrap();

        // The pick arrives form-encoded, as a browser submits the checkbox
        // value: `&` percent-encoded, the space as `+`.
        let response = warp::test::request()
            .method("GET")
            .path("/?download=zip&pick=a%26b+c.txt")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        assert_eq!(zip_entry_names(response.body()), vec!["a&b c.txt"]);
    }

    #[tokio::test]
    async fn route_selection_with_any_invalid_pick_answers_404_not_a_full_zip() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let routes = routes_for(dir.path());

        for path in [
            "/?download=zip&pick=missing.txt",
            "/?download=zip&pick=a.txt&pick=missing.txt",
            "/?download=zip&pick=../a.txt",
            "/?download=zip&pick=sub%2Finner.txt",
            "/?download=zip&pick=%2Fetc%2Fhosts",
            "/?download=zip&pick=.",
            "/?download=zip&pick=",
        ] {
            let response = warp::test::request()
                .method("GET")
                .path(path)
                .reply(&routes)
                .await;
            assert_eq!(response.status(), 404, "{path}");
        }
    }

    #[tokio::test]
    async fn route_hidden_pick_is_404_by_default_and_served_with_the_flag() {
        let _lock = crate::zip_stream::ZIP_TEST_LOCK.lock().await;
        let dir = tempdir().unwrap();
        fs::write(dir.path().join(".hidden"), "h").unwrap();

        let blocked = warp::test::request()
            .method("GET")
            .path("/?download=zip&pick=.hidden")
            .reply(&routes_for(dir.path()))
            .await;
        assert_eq!(blocked.status(), 404);

        let allowed = warp::test::request()
            .method("GET")
            .path("/?download=zip&pick=.hidden")
            .reply(&build_routes(dir.path().to_path_buf(), true))
            .await;
        assert_eq!(allowed.status(), 200);
        assert_eq!(zip_entry_names(allowed.body()), vec![".hidden"]);
    }

    #[tokio::test]
    async fn route_pick_without_download_serves_the_listing() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();

        let response = warp::test::request()
            .method("GET")
            .path("/?pick=a.txt")
            .reply(&routes_for(dir.path()))
            .await;

        assert_eq!(response.status(), 200);
        let content_type = response
            .headers()
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(content_type.starts_with("text/html"));
    }

    #[tokio::test]
    async fn route_head_selection_validates_picks_and_answers_headers_only() {
        // No zip lock: a selection HEAD takes no build slot.
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("a.txt"), "x").unwrap();
        let routes = routes_for(dir.path());

        let ok = warp::test::request()
            .method("HEAD")
            .path("/?download=zip&pick=a.txt")
            .reply(&routes)
            .await;
        assert_eq!(ok.status(), 200);
        assert!(ok.body().is_empty());
        let disposition = ok
            .headers()
            .get("content-disposition")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(disposition.contains("-selection.zip"));

        let bad = warp::test::request()
            .method("HEAD")
            .path("/?download=zip&pick=missing.txt")
            .reply(&routes)
            .await;
        assert_eq!(bad.status(), 404);
    }
}
