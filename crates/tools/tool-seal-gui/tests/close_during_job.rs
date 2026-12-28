//! A close with a batch still running: the batch finishes, and only then does the process end. The
//! app runs in a child process of its own, over a temporary folder, without a window.
//!
//! Windows only: Rune's event loop needs a display on the other systems. It runs on the main thread
//! alone, so this program has no test harness.

#[cfg(windows)]
fn main() {
    use common_gui_rune::test_harness::child::child_case;

    match child_case().as_deref() {
        None => on_windows::check_all(),
        Some(on_windows::CLOSE_DURING_BATCH) => on_windows::close_during_a_batch(),
        Some(case) => panic!("no such case: {case}"),
    }
}

#[cfg(not(windows))]
fn main() {
    println!("skipped: this case needs Windows");
}

#[cfg(windows)]
mod on_windows {
    use common_cli::app_logger::FileLogging;
    use common_gui_rune::test_harness::child::{child, finish};
    use common_gui_rune::window::run_watched;
    use rune::TextEdit;
    use seal_crypto::engine;
    use seal_crypto::keys::{Identity, generate_identity, public_key_of};
    use seal_gui::config::ConfigStore;
    use seal_gui::seal_gui_app::run_with;
    use seal_gui::services::dispatch;
    use seal_gui::state::files::FilesInput;
    use seal_gui::state::{Input, Tab};
    use std::env;
    use std::fs::{self, File};
    use std::io::BufReader;
    use std::path::{Path, PathBuf};

    pub const CLOSE_DURING_BATCH: &str = "close-during-a-batch";
    const HOME_VARIABLE: &str = "SEAL_GUI_TEST_HOME";
    const FOLDER_VARIABLE: &str = "SEAL_GUI_TEST_FOLDER";
    const PUBLIC_KEY_VARIABLE: &str = "SEAL_GUI_TEST_PUBLIC_KEY";
    const BATCH_RUNS: &str = "the batch runs: true";
    const RETURNED: &str = "run_with returned: Ok(None)";
    const NAMES: [&str; 3] = ["a.bin", "b.bin", "c.bin"];
    const FILE_SIZE: usize = 4 * 1024 * 1024;

    pub fn check_all() {
        a_close_during_a_batch_waits_for_every_file();
        println!("a_close_during_a_batch_waits_for_every_file: ok");
    }

    fn a_close_during_a_batch_waits_for_every_file() {
        let home = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let identity = generate_identity();
        for (fill, name) in (1u8..).zip(NAMES) {
            fs::write(folder.path().join(name), vec![fill; FILE_SIZE]).unwrap();
        }

        let output = finish(
            child(CLOSE_DURING_BATCH)
                .env(HOME_VARIABLE, home.path())
                .env(FOLDER_VARIABLE, folder.path())
                .env(PUBLIC_KEY_VARIABLE, public_key_of(&identity)),
        );

        let said = String::from_utf8_lossy(&output.stdout);
        let left = names_in(folder.path());
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(said.contains(BATCH_RUNS), "{output:?}");
        assert!(
            said.contains(RETURNED),
            "the folder holds {left:?}: {output:?}"
        );
        assert_eq!(
            left,
            [
                "a.bin",
                "a.bin.age",
                "b.bin",
                "b.bin.age",
                "c.bin",
                "c.bin.age"
            ]
        );
        for name in NAMES {
            let plain = fs::read(folder.path().join(name)).unwrap();
            let opened = open_sealed(&folder.path().join(format!("{name}.age")), &identity);
            assert!(opened == plain, "{name} does not open to what was sealed");
        }
    }

    pub fn close_during_a_batch() {
        let home = PathBuf::from(env::var_os(HOME_VARIABLE).unwrap());
        let folder = PathBuf::from(env::var_os(FOLDER_VARIABLE).unwrap());
        let public_key = env::var(PUBLIC_KEY_VARIABLE).unwrap();
        let files = NAMES.map(|name| folder.join(name)).to_vec();
        let boot = ConfigStore::boot(Some(home), |_| None);

        let result = run_with(boot, FileLogging::Off, |app, hooks, context| {
            let handle = app.handle();
            let closing = handle.clone();
            handle.update_if(move |state, tx| {
                state.files.picker.other_key = TextEdit::new(public_key);
                dispatch(state, tx, Input::Files(FilesInput::AddPaths(files)));
                dispatch(state, tx, Input::Files(FilesInput::StartPressed));
                println!("the batch runs: {}", state.running_on(Tab::Files));
                closing.quit();
                true
            });
            run_watched(app.windowless(), hooks, context)
        });

        println!("run_with returned: {result:?}");
    }

    fn names_in(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort_unstable();
        names
    }

    fn open_sealed(path: &Path, identity: &Identity) -> Vec<u8> {
        let mut sealed = BufReader::new(File::open(path).unwrap());
        let mut opened = Vec::new();
        engine::decrypt(std::slice::from_ref(identity), &mut sealed, &mut opened).unwrap();
        opened
    }
}
