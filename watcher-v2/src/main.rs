//! watcher-v2 binary entry point (macOS only - the watcher is an
//! AX-consuming process). On other platforms this target compiles to a
//! stub so the workspace stays green.
#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    watcher_v2::runner::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("watcher-v2 runs on macOS only (AXObserver bridge)");
    std::process::exit(2);
}
