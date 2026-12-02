use std::io::{self, BufRead, IsTerminal, Write};

use camino::{Utf8Path, Utf8PathBuf};
use tracing::debug;

use crate::files::discover::{
    DiscoverError, REQUESTS_DIR_NAME, binary_folder, pick_requests_root, requests_home,
};
use crate::files::{FileResolver, ResolveError};

/// A requests root to use, or the two collections that both hold the request.
#[derive(Debug, PartialEq, Eq)]
enum Pick {
    Use(Utf8PathBuf),
    Ask {
        beside_binary: Utf8PathBuf,
        current: Utf8PathBuf,
    },
}

/// Finds the requests root for `api`/`file`: the folder `WHURL_REQUEST_HOME` names when it is
/// set; otherwise, of `requests` in the working folder and `requests` next to the whurl binary,
/// the one that holds `api`/`file`. When both hold it, the user picks one in a terminal;
/// elsewhere this stops and names both. When neither holds it, the working folder's is
/// returned (or the binary's when the working folder has none).
///
/// # Errors
///
/// `BothCollectionsHold` when both collections hold the request and stdin or stderr is not a
/// terminal; `ChoiceCancelled` when the user picks neither; `Prompt` when the question can't be
/// written or the answer read; and every error `locate_requests_root` returns.
pub fn locate_requests_root_for(api: &str, file: &str) -> Result<Utf8PathBuf, DiscoverError> {
    if let Some(root) = requests_home()? {
        return Ok(root);
    }

    match choose_root_for(Utf8Path::new(REQUESTS_DIR_NAME), binary_folder, api, file)? {
        Pick::Use(root) => Ok(root),
        Pick::Ask {
            beside_binary,
            current,
        } => ask_in_terminal(&format!("{api}/{file}"), &beside_binary, &current),
    }
}

/// Picks between `current` and `requests` inside the folder `binary_folder` returns, by which of
/// them holds `api`/`file`. Two spellings of one folder count as one collection: `current`.
fn choose_root_for(
    current: &Utf8Path,
    binary_folder: impl FnOnce() -> Result<Utf8PathBuf, DiscoverError>,
    api: &str,
    file: &str,
) -> Result<Pick, DiscoverError> {
    if !current.is_dir() {
        return pick_requests_root(current, binary_folder).map(Pick::Use);
    }

    let beside_binary = match binary_folder() {
        Ok(folder) => folder.join(REQUESTS_DIR_NAME),
        Err(error) => {
            // Without the binary's folder there is no second collection to compare or to fall
            // back to, so the working folder's is the only one this run can use.
            debug!(error = %error, "binary folder unknown; using the working folder's requests");
            return Ok(Pick::Use(current.to_path_buf()));
        }
    };
    if !beside_binary.is_dir() || is_same_folder(&beside_binary, current) {
        return Ok(Pick::Use(current.to_path_buf()));
    }

    match (holds(&beside_binary, api, file), holds(current, api, file)) {
        (true, true) => Ok(Pick::Ask {
            beside_binary,
            current: current.to_path_buf(),
        }),
        (true, false) => Ok(Pick::Use(beside_binary)),
        (false, _) => Ok(Pick::Use(current.to_path_buf())),
    }
}

/// Whether `a` and `b` name one folder once links and relative parts are resolved. A path that
/// can't be resolved counts as a different folder.
fn is_same_folder(a: &Utf8Path, b: &Utf8Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Whether the collection at `root` holds `api`/`file`.
fn holds(root: &Utf8Path, api: &str, file: &str) -> bool {
    match FileResolver::new(root.to_path_buf()).resolve_run_context(api, file) {
        Ok(_) => true,
        Err(ResolveError::ApiNotFound { .. } | ResolveError::FileNotFound { .. }) => false,
        // These depend on the names, not on the collection, so both collections answer the
        // same; the run resolves the chosen root again and reports them.
        Err(ResolveError::InvalidComponent { .. } | ResolveError::OutsideRequestsRoot { .. }) => {
            false
        }
    }
}

/// Asks on stderr which collection to run and reads the answer from stdin, when both are
/// terminals; otherwise stops with both collections named.
fn ask_in_terminal(
    request: &str,
    beside_binary: &Utf8Path,
    current: &Utf8Path,
) -> Result<Utf8PathBuf, DiscoverError> {
    let stdin = io::stdin();
    let stderr = io::stderr();
    let interactive = stdin.is_terminal() && stderr.is_terminal();

    ask_or_stop(
        interactive,
        stdin.lock(),
        stderr.lock(),
        request,
        beside_binary,
        current,
    )
}

/// When `interactive`, writes the question to `output` and reads one answer line from `input`:
/// `1` picks `beside_binary`, `2` picks `current`, and anything else (end of input included)
/// cancels. Otherwise returns `BothCollectionsHold`, writing and reading nothing.
fn ask_or_stop(
    interactive: bool,
    mut input: impl BufRead,
    mut output: impl Write,
    request: &str,
    beside_binary: &Utf8Path,
    current: &Utf8Path,
) -> Result<Utf8PathBuf, DiscoverError> {
    if !interactive {
        return Err(DiscoverError::BothCollectionsHold {
            request: request.to_owned(),
            beside_binary: beside_binary.to_path_buf(),
            current: current.to_path_buf(),
        });
    }

    let question = format!(
        "Both collections hold {request}:\n  1. {beside_binary} (next to the whurl binary)\n  2. {current} (current folder)\nRun which one? [1/2, anything else cancels]: "
    );
    output
        .write_all(question.as_bytes())
        .map_err(DiscoverError::Prompt)?;

    let mut answer = String::new();
    input
        .read_line(&mut answer)
        .map_err(DiscoverError::Prompt)?;

    match answer.trim() {
        "1" => Ok(beside_binary.to_path_buf()),
        "2" => Ok(current.to_path_buf()),
        _ => Err(DiscoverError::ChoiceCancelled),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Cursor;
    use std::path::Path;
    use tempfile::{TempDir, tempdir};

    const API: &str = "shop";
    const FILE: &str = "order";

    struct Roots {
        _temp: TempDir,
        current: Utf8PathBuf,
        binary: Utf8PathBuf,
    }

    impl Roots {
        fn beside_binary(&self) -> Utf8PathBuf {
            self.binary.join(REQUESTS_DIR_NAME)
        }
    }

    fn utf8(path: &Path) -> Utf8PathBuf {
        Utf8PathBuf::from_path_buf(path.to_path_buf()).expect("utf8 path")
    }

    fn roots() -> Roots {
        let temp = tempdir().expect("tempdir");
        let current = utf8(&temp.path().join("work").join(REQUESTS_DIR_NAME));
        let binary = utf8(&temp.path().join("bin"));
        Roots {
            _temp: temp,
            current,
            binary,
        }
    }

    fn add_collection(root: &Utf8Path) {
        fs::create_dir_all(root.join("other")).expect("collection");
    }

    fn add_request(root: &Utf8Path) {
        fs::create_dir_all(root.join(API)).expect("api folder");
        fs::write(
            root.join(API).join("order.hurl"),
            "GET https://example.com\n",
        )
        .expect("request file");
    }

    #[test]
    fn without_a_working_folder_collection_the_binary_one_is_used() {
        let roots = roots();
        add_collection(&roots.beside_binary());

        let pick =
            choose_root_for(&roots.current, || Ok(roots.binary.clone()), API, FILE).expect("pick");

        assert_eq!(pick, Pick::Use(roots.beside_binary()));
    }

    #[test]
    fn a_working_folder_collection_alone_is_used() {
        let roots = roots();
        add_collection(&roots.current);

        let pick =
            choose_root_for(&roots.current, || Ok(roots.binary.clone()), API, FILE).expect("pick");

        assert_eq!(pick, Pick::Use(roots.current.clone()));
    }

    #[test]
    fn an_unknown_binary_folder_leaves_the_working_folder_collection() {
        let roots = roots();
        add_request(&roots.current);

        let pick = choose_root_for(
            &roots.current,
            || Err(DiscoverError::ExecutableWithoutParent),
            API,
            FILE,
        )
        .expect("pick");

        assert_eq!(pick, Pick::Use(roots.current.clone()));
    }

    #[test]
    fn only_the_binary_collection_holding_the_request_is_used() {
        let roots = roots();
        add_collection(&roots.current);
        add_request(&roots.beside_binary());

        let pick =
            choose_root_for(&roots.current, || Ok(roots.binary.clone()), API, FILE).expect("pick");

        assert_eq!(pick, Pick::Use(roots.beside_binary()));
    }

    #[test]
    fn only_the_working_folder_collection_holding_the_request_is_used() {
        let roots = roots();
        add_request(&roots.current);
        add_collection(&roots.beside_binary());

        let pick =
            choose_root_for(&roots.current, || Ok(roots.binary.clone()), API, FILE).expect("pick");

        assert_eq!(pick, Pick::Use(roots.current.clone()));
    }

    #[test]
    fn when_neither_collection_holds_the_request_the_working_folder_is_used() {
        let roots = roots();
        add_collection(&roots.current);
        add_collection(&roots.beside_binary());

        let pick =
            choose_root_for(&roots.current, || Ok(roots.binary.clone()), API, FILE).expect("pick");

        assert_eq!(pick, Pick::Use(roots.current.clone()));
    }

    #[test]
    fn when_both_collections_hold_the_request_the_user_is_asked() {
        let roots = roots();
        add_request(&roots.current);
        add_request(&roots.beside_binary());

        let pick =
            choose_root_for(&roots.current, || Ok(roots.binary.clone()), API, FILE).expect("pick");

        assert_eq!(
            pick,
            Pick::Ask {
                beside_binary: roots.beside_binary(),
                current: roots.current.clone(),
            }
        );
    }

    #[test]
    fn an_invalid_api_name_leaves_the_working_folder_without_asking() {
        let roots = roots();
        add_request(&roots.current);
        add_request(&roots.beside_binary());

        let pick =
            choose_root_for(&roots.current, || Ok(roots.binary.clone()), "..", FILE).expect("pick");

        assert_eq!(pick, Pick::Use(roots.current.clone()));
    }

    #[test]
    fn the_binary_collection_reached_by_another_spelling_is_used_without_asking() {
        let roots = roots();
        add_request(&roots.beside_binary());
        let current = roots.binary.join("..").join("bin").join(REQUESTS_DIR_NAME);

        let pick = choose_root_for(&current, || Ok(roots.binary.clone()), API, FILE).expect("pick");

        assert_eq!(pick, Pick::Use(current));
    }

    #[test]
    fn a_path_that_cannot_be_resolved_is_a_different_folder() {
        let roots = roots();
        add_collection(&roots.current);

        assert!(!is_same_folder(&roots.current, &roots.beside_binary()));
    }

    fn answer(input: &[u8]) -> (Result<Utf8PathBuf, DiscoverError>, String) {
        let mut output = Vec::new();
        let result = ask_or_stop(
            true,
            Cursor::new(input.to_vec()),
            &mut output,
            "shop/order",
            Utf8Path::new("bin/requests"),
            Utf8Path::new("requests"),
        );
        (result, String::from_utf8(output).expect("utf8 prompt"))
    }

    #[test]
    fn answering_1_picks_the_collection_next_to_the_binary() {
        let (result, _) = answer(b"1\n");

        assert_eq!(result.expect("choice"), Utf8PathBuf::from("bin/requests"));
    }

    #[test]
    fn answering_2_picks_the_working_folder_collection() {
        let (result, _) = answer(b" 2 \n");

        assert_eq!(result.expect("choice"), Utf8PathBuf::from("requests"));
    }

    #[test]
    fn an_empty_answer_cancels() {
        let (result, _) = answer(b"\n");

        assert!(matches!(result, Err(DiscoverError::ChoiceCancelled)));
    }

    #[test]
    fn any_other_answer_cancels() {
        let (result, _) = answer(b"yes\n");

        assert!(matches!(result, Err(DiscoverError::ChoiceCancelled)));
    }

    #[test]
    fn end_of_input_cancels() {
        let (result, _) = answer(b"");

        assert!(matches!(result, Err(DiscoverError::ChoiceCancelled)));
    }

    #[test]
    fn the_question_names_the_request_and_both_collections_binary_first() {
        let (_, prompt) = answer(b"1\n");

        assert_eq!(
            prompt,
            "Both collections hold shop/order:\n  1. bin/requests (next to the whurl binary)\n  2. requests (current folder)\nRun which one? [1/2, anything else cancels]: "
        );
    }

    #[test]
    fn an_unreadable_answer_is_a_prompt_error() {
        let (result, _) = answer(&[0xFF, b'\n']);

        assert!(matches!(result, Err(DiscoverError::Prompt(_))));
    }

    struct FailingWriter;

    impl Write for FailingWriter {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("stderr closed"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_question_that_cannot_be_written_is_a_prompt_error_and_reads_nothing() {
        let mut input = Cursor::new(b"1\n".to_vec());

        let result = ask_or_stop(
            true,
            &mut input,
            FailingWriter,
            "shop/order",
            Utf8Path::new("bin/requests"),
            Utf8Path::new("requests"),
        );

        assert!(matches!(result, Err(DiscoverError::Prompt(_))));
        assert_eq!(input.position(), 0);
    }

    #[test]
    fn outside_a_terminal_it_stops_naming_both_without_asking() {
        let mut input = Cursor::new(b"1\n".to_vec());
        let mut output = Vec::new();

        let result = ask_or_stop(
            false,
            &mut input,
            &mut output,
            "shop/order",
            Utf8Path::new("bin/requests"),
            Utf8Path::new("requests"),
        );

        let error = result.expect_err("stops");
        assert!(matches!(error, DiscoverError::BothCollectionsHold { .. }));
        assert_eq!(
            error.to_string(),
            "both bin/requests (next to the whurl binary) and requests (current folder) hold shop/order; set WHURL_REQUEST_HOME to the one to use"
        );
        assert!(output.is_empty());
        assert_eq!(input.position(), 0);
    }
}
