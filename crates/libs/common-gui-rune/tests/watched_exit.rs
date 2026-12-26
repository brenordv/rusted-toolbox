//! How a process that runs an app through `run_watched` ends, each case in a child process of its
//! own: a quit of the running app, and a window that could not be created. Every app is windowless.
//!
//! Windows only: Rune's event loop needs a display on the other systems. It runs on the main thread
//! alone, so this program has no test harness.

#[cfg(windows)]
fn main() {
    use common_gui_rune::test_harness::child::child_case;

    match child_case().as_deref() {
        None => on_windows::check_all(),
        Some(on_windows::QUIT) => on_windows::quit_the_running_app(),
        Some(on_windows::NO_WINDOW) => on_windows::run_with_no_window(),
        Some(case) => panic!("no such case: {case}"),
    }
}

#[cfg(not(windows))]
fn main() {
    println!("skipped: these cases need Windows");
}

#[cfg(windows)]
mod on_windows {
    use common_gui_rune::test_harness::child::{child, finish};
    use common_gui_rune::window::{WatchHooks, run_watched};
    use rune::{App, AppSpec, GpuLossPolicy, el, wgpu};
    use std::process::Output;
    use std::sync::mpsc;
    use std::thread;

    pub const QUIT: &str = "quit";
    pub const NO_WINDOW: &str = "no-window";
    const CONTEXT: &str = "Could not start";
    const INIT_RAN: &str = "init ran";
    const RETURNED: &str = "run_watched returned: ";

    pub fn check_all() {
        a_quit_ends_the_process_without_dropping_the_state();
        println!("a_quit_ends_the_process_without_dropping_the_state: ok");
        a_window_that_cannot_be_created_returns_the_reason();
        println!("a_window_that_cannot_be_created_returns_the_reason: ok");
    }

    fn a_quit_ends_the_process_without_dropping_the_state() {
        let output = finish(&mut child(QUIT));

        let said = stdout_of(&output);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(said.contains(INIT_RAN), "{output:?}");
        assert!(!said.contains(RETURNED), "{output:?}");
    }

    fn a_window_that_cannot_be_created_returns_the_reason() {
        let output = finish(&mut child(NO_WINDOW));

        let said = stdout_of(&output);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(said.contains(INIT_RAN), "{output:?}");
        assert!(said.contains(&format!("{RETURNED}Ok(Some(")), "{output:?}");
    }

    /// App state whose drop never ends.
    struct NeverDrops;

    impl Drop for NeverDrops {
        fn drop(&mut self) {
            loop {
                thread::park();
            }
        }
    }

    pub fn quit_the_running_app() {
        let spec = AppSpec::new("test", (100.0, 100.0), || NeverDrops, |_, _| el());
        let app = App::new(spec).windowless();
        let handle = app.handle();
        let (started, init_ran) = mpsc::channel();
        let app = app.init(move || {
            println!("{INIT_RAN}");
            started.send(()).unwrap();
            NeverDrops
        });
        thread::spawn(move || {
            init_ran.recv().unwrap();
            handle.quit();
        });

        let result = run_watched(app, no_hooks(), CONTEXT);

        println!("{RETURNED}{result:?}");
    }

    /// Rune publishes the loss of the only GPU device it may use as the window's error.
    pub fn run_with_no_window() {
        let spec = AppSpec::new("test", (100.0, 100.0), || (), |_, _| el());
        let app = App::new(spec)
            .windowless()
            .gpu_loss_policy(GpuLossPolicy::Terminal);
        let handle = app.handle();
        let app = app.init(move || {
            println!("{INIT_RAN}");
            handle.warm_gpu_with(wgpu::Features::empty(), |device| device.destroy());
        });

        let result = run_watched(app, no_hooks(), CONTEXT);

        println!("{RETURNED}{result:?}");
    }

    fn no_hooks<S>() -> WatchHooks<S> {
        WatchHooks {
            shown: |_, _| false,
            appearance: |_, _| false,
        }
    }

    fn stdout_of(output: &Output) -> String {
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}
