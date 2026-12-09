//! CEF's subprocess entry point.
//!
//! Chromium runs its renderer, GPU and utility processes by re-executing this program with
//! `--type=...` on the command line, so `cef::execute_process` has to be the first thing that
//! happens in `main`: before any window, any argument parsing of our own, any logging. If it is
//! not the first thing, the subprocess comes up as a second copy of the application (measured in
//! the WebKit path, which is the same class of mistake) and the browser never renders.
//!
//! Started by hand with no `--type=` argument, it is a probe: it loads the engine, reports the
//! version it linked against, and exits. That is the one-line answer to "does CEF work here".

/// Where this application's Chromium cache belongs.
fn dirs_cache() -> String {
    let base = std::env::var("XDG_CACHE_HOME").unwrap_or_else(|_| {
        format!(
            "{}/.cache",
            std::env::var("HOME").unwrap_or_else(|_| ".".into())
        )
    });
    let path = format!("{base}/nextlayer-rust/cef");
    let _ = std::fs::create_dir_all(&path);
    path
}

fn main() {
    // Chromium's own arguments are parsed by CEF; ours are none, so nothing else touches argv.
    let main_args = cef::args::Args::new();
    let exit_code =
        cef::execute_process(Some(main_args.as_main_args()), None, std::ptr::null_mut());
    if exit_code >= 0 {
        // This process *is* one of Chromium's helpers. Its work is done inside the engine.
        std::process::exit(exit_code);
    }

    // Not a subprocess: the browser itself. Initialise the engine and report what we got.
    // The paths are the ones CEF's own distribution expects: resources (icudtl.dat, the .pak
    // files) and locales sit at the root of the CEF tree, and the subprocess re-executes this same
    // binary. No sandbox: the sandbox refuses to start unless the helper is a separate signed
    // program, which is Windows and macOS machinery, not ours.
    let cef_path = std::env::var("CEF_PATH").unwrap_or_default();
    let exe = std::env::current_exe().unwrap_or_default();
    let mut settings = cef::Settings {
        no_sandbox: 1,
        windowless_rendering_enabled: 1,
        browser_subprocess_path: exe.to_string_lossy().as_ref().into(),
        resources_dir_path: cef_path.as_str().into(),
        locales_dir_path: format!("{cef_path}/locales").as_str().into(),
        // Without this CEF picks a shared default and two copies of the application collide on
        // one cache, which Chromium calls out itself with a warning at startup (measured).
        root_cache_path: dirs_cache().as_str().into(),
        ..Default::default()
    };
    let ok = cef::initialize(
        Some(main_args.as_main_args()),
        Some(&mut settings),
        None,
        std::ptr::null_mut(),
    );
    if ok == 0 {
        eprintln!("nextlayer-cef-helper: cef::initialize refused to start");
        std::process::exit(1);
    }

    let version = unsafe {
        let raw = cef::api_hash(cef::sys::CEF_API_VERSION, 0);
        if raw.is_null() {
            "unknown".to_string()
        } else {
            std::ffi::CStr::from_ptr(raw as *const std::os::raw::c_char)
                .to_string_lossy()
                .into_owned()
        }
    };
    println!("cef {} initialised", version);

    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.iter().any(|a| a == "--probe") {
        println!("cef_path={}", std::env::var("CEF_PATH").unwrap_or_default());
    }

    cef::shutdown();
}
