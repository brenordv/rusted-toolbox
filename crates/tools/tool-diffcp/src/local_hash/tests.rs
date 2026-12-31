use super::*;
use crate::test_support::{Machine, error_text};

#[tokio::test]
async fn each_file_has_its_own_result_in_the_order_of_the_list() {
    let machine = Machine::without_terminal();
    let long: Vec<u8> = (0..SIZE_128KB * 2 + 1).map(|index| index as u8).collect();
    let paths = vec![
        machine.write_file("long", &long),
        machine.write_file("empty", ""),
        machine.path("missing"),
        machine.write_file("hello", "hello"),
    ];

    let mut hashes = hash_files(paths, Arc::default()).await.unwrap();

    assert_eq!(
        hashes.pop().unwrap().unwrap()[..4],
        [0x2c, 0xf2, 0x4d, 0xba]
    );
    let error = error_text(hashes.pop().unwrap());
    assert!(
        error.starts_with("failed to open the local file: "),
        "{error}"
    );
    assert_eq!(
        hashes.pop().unwrap().unwrap()[..4],
        [0xe3, 0xb0, 0xc4, 0x42]
    );
    let expected = Hash::from(Sha256::digest(&long));
    assert_eq!(hashes.pop().unwrap().unwrap(), expected);
}

#[tokio::test]
async fn ctrl_c_ends_the_hashing_with_the_marker() {
    let machine = Machine::without_terminal();
    let paths = vec![machine.write_file("a.txt", "a")];

    let error = hash_files(paths, Arc::new(AtomicBool::new(true)))
        .await
        .unwrap_err();

    assert!(error.is::<Interrupted>(), "{error:#}");
}

/// Checks that `path` can be opened and not read.
async fn assert_unreadable(path: PathBuf) {
    let mut hashes = hash_files(vec![path], Arc::default()).await.unwrap();

    let error = error_text(hashes.pop().unwrap());
    assert!(
        error.starts_with("failed to read the local file: "),
        "{error}"
    );
}

/// Windows refuses to open a folder.
#[cfg(unix)]
#[tokio::test]
async fn a_folder_cannot_be_hashed() {
    assert_unreadable(Machine::without_terminal().path("")).await;
}

/// On Unix, a lock does not stop other readers.
#[cfg(windows)]
#[tokio::test]
async fn a_locked_file_cannot_be_hashed() {
    let machine = Machine::without_terminal();
    let path = machine.write_file("a.txt", "hello");
    let file = File::open(&path).unwrap();
    file.lock().unwrap();

    assert_unreadable(path).await;
}

#[tokio::test]
async fn a_panic_is_an_error_of_the_whole_list() {
    let paths = vec![PathBuf::from("a"), PathBuf::from("b")];

    let result = each_file(paths, |path| {
        assert_ne!(path, Path::new("b"), "something is wrong");
        Ok(Hash::default())
    })
    .await;

    let error = result.unwrap_err();
    assert!(!error.is::<Interrupted>());
    let error = format!("{error:#}");
    assert!(
        error.starts_with("the hashes of the local files failed: "),
        "{error}"
    );
}
