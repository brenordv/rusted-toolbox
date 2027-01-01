//! The destination text of the command line: `[user@]host:[path]`.

use anyhow::{Context, Result, bail};
use common_utils::string_utils::escape_for_terminal_display;
use std::net::IpAddr;

/// Who to log in as, where, and the path on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTarget {
    pub user: String,
    /// In the form of [`standard_host`], and an IPv6 address without its brackets.
    pub host: String,
    /// Empty for the home folder. Without a `/` at the start, it begins in the home folder.
    pub path: String,
}

impl RemoteTarget {
    /// Reads `text`. `default_user` is the name to use when `text` has none.
    ///
    /// # Errors
    /// When `text` is a local path, has no `:`, has no host, has no user name and there is no
    /// default, or has the home folder of another user (`~other/x`).
    pub fn parse(text: &str, default_user: Option<String>) -> Result<Self> {
        if is_windows_path(text) {
            bail!("this is a local path, and the destination must be remote: `user@host:/path`");
        }
        let (account, path) =
            split_at_path(text).context("the destination must be `user@host:/path`")?;
        let (user, host) = match account.rsplit_once('@') {
            Some((user, host)) => (user.to_owned(), host),
            None => (default_user.unwrap_or_default(), account),
        };
        if user.is_empty() {
            bail!("the user name is missing: write the destination as `user@host:/path`");
        }
        let host = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
            .unwrap_or(host);
        if host.is_empty() {
            bail!(
                "the host is missing: write the destination as `user@host:/path`, with an IPv6 \
                 address in brackets"
            );
        }
        Ok(Self {
            user,
            host: standard_host(host),
            path: path_from_home(path)?,
        })
    }

    /// `user@host`, safe to print in a terminal.
    pub fn account(&self) -> String {
        escape_for_terminal_display(&format!("{}@{}", self.user, self.host))
    }
}

/// `host` in the one form that `known_hosts` uses: an IP address in its standard form, and a name in
/// lower case. The zone of an IPv6 address, after its `%`, stays as it is: it names a network interface,
/// and those can have upper case letters.
pub fn standard_host(host: &str) -> String {
    if let Some((address, zone)) = host.split_once('%') {
        return format!("{}%{zone}", standard_host(address));
    }
    match host.parse::<IpAddr>() {
        Ok(address) => address.to_string(),
        Err(_) => host.to_lowercase(),
    }
}

/// Whether `text` starts with a drive letter, as `C:\x` and `C:/x` do.
fn is_windows_path(text: &str) -> bool {
    matches!(
        text.as_bytes(),
        [letter, b':', b'\\' | b'/', ..] if letter.is_ascii_alphabetic()
    )
}

/// `text` on both sides of its first `:` outside of brackets.
fn split_at_path(text: &str) -> Option<(&str, &str)> {
    let mut in_brackets = false;
    let colon = text.find(|c| {
        match c {
            '[' => in_brackets = true,
            ']' => in_brackets = false,
            _ => {}
        }
        c == ':' && !in_brackets
    })?;
    Some((&text[..colon], &text[colon + 1..]))
}

/// `path` without the `~` of the user's own home folder.
fn path_from_home(path: &str) -> Result<String> {
    if path == "~" {
        return Ok(String::new());
    }
    if let Some(inside) = path.strip_prefix("~/") {
        return Ok(inside.trim_start_matches('/').to_owned());
    }
    if path.starts_with('~') {
        bail!("the home folder of another user (`~name`) is not supported: write the full path");
    }
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn parse(text: &str) -> Result<RemoteTarget> {
        RemoteTarget::parse(text, Some("local-name".to_owned()))
    }

    #[rstest]
    #[case::full("ana@host:/srv/app", "ana", "host", "/srv/app")]
    #[case::no_user("host:/srv", "local-name", "host", "/srv")]
    #[case::path_from_home("ana@host:docs/x", "ana", "host", "docs/x")]
    #[case::empty_path("ana@host:", "ana", "host", "")]
    #[case::home("ana@host:~", "ana", "host", "")]
    #[case::home_with_slash("ana@host:~/", "ana", "host", "")]
    #[case::in_home("ana@host:~/docs/x", "ana", "host", "docs/x")]
    #[case::in_home_with_two_slashes("ana@host:~//docs", "ana", "host", "docs")]
    #[case::colon_in_path("ana@host:/a:b", "ana", "host", "/a:b")]
    #[case::at_sign_in_path("host:/a@b", "local-name", "host", "/a@b")]
    #[case::at_sign_in_user("ana@corp@host:/x", "ana@corp", "host", "/x")]
    #[case::drive_letter_after_the_host("ana@host:C:/x", "ana", "host", "C:/x")]
    #[case::one_letter_host("ana@c:/x", "ana", "c", "/x")]
    #[case::one_letter_host_with_a_path_from_home("c:x", "local-name", "c", "x")]
    #[case::ipv6("ana@[::1]:/x", "ana", "::1", "/x")]
    #[case::ipv6_without_a_path("ana@[::1]:", "ana", "::1", "")]
    #[case::ipv6_without_a_user("[fe80::1]:/x", "local-name", "fe80::1", "/x")]
    #[case::ipv6_in_a_long_form("ana@[0:0:0:0:0:0:0:1]:/x", "ana", "::1", "/x")]
    #[case::ipv6_in_upper_case("ana@[FE80::A]:/x", "ana", "fe80::a", "/x")]
    #[case::ipv6_with_a_zone("ana@[FE80::1%enP2p1s0]:/x", "ana", "fe80::1%enP2p1s0", "/x")]
    #[case::ipv4("ana@10.0.0.7:/x", "ana", "10.0.0.7", "/x")]
    #[case::host_in_upper_case("Ana@Example.COM:/X", "Ana", "example.com", "/X")]
    fn parse_splits_the_text(
        #[case] text: &str,
        #[case] user: &str,
        #[case] host: &str,
        #[case] path: &str,
    ) {
        let target = parse(text).unwrap();

        assert_eq!(
            (&*target.user, &*target.host, &*target.path),
            (user, host, path)
        );
    }

    #[rstest]
    #[case::no_colon("some/folder", "must be `user@host:/path`")]
    #[case::no_colon_after_an_ipv6_host("ana@[::1]", "must be `user@host:/path`")]
    #[case::windows_path(r"C:\files", "local path")]
    #[case::windows_path_with_slashes("c:/files", "local path")]
    #[case::windows_path_with_an_at_sign("C:/files/a@b", "local path")]
    #[case::other_home("ana@host:~bob/x", "home folder of another user")]
    #[case::other_home_alone("ana@host:~bob", "home folder of another user")]
    #[case::empty_host("ana@:/x", "host is missing")]
    #[case::empty_brackets("ana@[]:/x", "host is missing")]
    #[case::ipv6_without_brackets("ana@::1:/x", "brackets")]
    #[case::empty_user("@host:/x", "user name is missing")]
    fn parse_refuses_a_text_that_names_no_remote_place(#[case] text: &str, #[case] message: &str) {
        let error = parse(text).unwrap_err().to_string();

        assert!(error.contains(message), "{error}");
    }

    #[rstest]
    #[case::not_set(None)]
    #[case::empty(Some(String::new()))]
    fn parse_asks_for_the_user_when_the_system_has_no_name(#[case] default_user: Option<String>) {
        let error = RemoteTarget::parse("host:/x", default_user)
            .unwrap_err()
            .to_string();

        assert!(error.contains("`user@host:/path`"), "{error}");
        assert!(error.contains("user name is missing"), "{error}");
    }

    #[test]
    fn account_is_safe_to_print() {
        let target = parse("a\u{1b}c@host:/x").unwrap();

        assert_eq!(target.account(), r"a\u{1b}c@host");
    }
}
