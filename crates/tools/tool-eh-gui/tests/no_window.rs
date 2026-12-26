//! What eh-gui's run does when its window cannot be created. The real app and its real services run
//! in a child process of their own, over a temporary folder, without a window.
//!
//! Windows only: Rune's event loop needs a display on the other systems. It runs on the main thread
//! alone, so this program has no test harness.

#[cfg(windows)]
fn main() {
    use common_gui_rune::test_harness::child::child_case;

    match child_case().as_deref() {
        None => on_windows::check_all(),
        Some(on_windows::NO_WINDOW) => on_windows::run_with_no_window(),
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
    use eh_gui::app::{build_app, preload_config};
    use eh_gui::services::ProdServices;
    use eh_gui::tasks::new_slot;
    use rune::{GpuLossPolicy, wgpu};
    use std::env;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub const NO_WINDOW: &str = "no-window";
    const STATE_BUILT: &str = "the first state is built";
    const RETURNED: &str = "try_run returned: Ok(()), window failed: true";

    pub fn check_all() {
        a_window_that_cannot_be_created_returns_from_the_run();
        println!("a_window_that_cannot_be_created_returns_from_the_run: ok");
    }

    fn a_window_that_cannot_be_created_returns_from_the_run() {
        let launch_folder = tempfile::tempdir().unwrap();

        let output = finish(child(NO_WINDOW).current_dir(launch_folder.path()));

        let said = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(said.contains(STATE_BUILT), "{output:?}");
        assert!(said.contains(RETURNED), "{output:?}");
    }

    /// Rune publishes the loss of the only GPU device it may use as the window's error.
    pub fn run_with_no_window() {
        let launch_folder = env::current_dir().unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let no_workspace = Err("no workspace in this test".to_owned());
        let preload = runtime.block_on(preload_config(
            &launch_folder,
            no_workspace,
            FileLogging::Off,
        ));
        let slot = Arc::new(new_slot(preload.data_paths()));
        let window_failed = Arc::new(AtomicBool::new(false));
        let (rt, failed) = (runtime.handle().clone(), Arc::clone(&window_failed));
        let app = build_app(
            move |handle| {
                println!("{STATE_BUILT}");
                handle.warm_gpu_with(wgpu::Features::empty(), |device| device.destroy());
                preload.into_state(Box::new(ProdServices::new(handle, rt, slot, failed)))
            },
            Some(Vec::new()),
        );

        let ran = app
            .windowless()
            .gpu_loss_policy(GpuLossPolicy::Terminal)
            .try_run();
        runtime.shutdown_background();

        println!(
            "try_run returned: {ran:?}, window failed: {}",
            window_failed.load(Ordering::Acquire)
        );
    }
}
