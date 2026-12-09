//! The page probe: a windowless Chromium at the panel's size, painted into a buffer we own.
//!
//! This answered the question the CEF plan had to settle before any of it could be wired into the
//! Device screen (docs/CEF-PLAN.md): **does a page render into memory here at all, at the size we
//! ask for, with nothing appearing on screen?** It did (D155), and the answer now lives in
//! `nextlayer_page::PageSurface` rather than in this file, which is why this file is short.
//!
//! What is left here is the one thing a library cannot do for itself: write the frame somewhere a
//! person can look at it. The PPM (P6) is the cheapest form that needs no dependency — fifteen bytes
//! of header, and ffmpeg or any image viewer reads it.
//!
//!     nextlayer-cef-page --url http://printer/ --out /tmp/page.ppm
//!     nextlayer-cef-page --url http://printer/ --out /tmp/page.ppm --size 1856x907 --seconds 15
//!
//! `--selftest` is the other job, and it is the one that says whether the surface *works* rather
//! than whether it compiles: it opens a page, resizes it, navigates it to a second address,
//! reloads it, and points it at a host that is not listening, checking each verb's own effect and
//! printing PASS/FAIL per line (exit 1 on any FAIL). A frame that renders is not the same thing as a
//! `resize()`, a `navigate()` or a `reload()` that reaches the browser, and only this says so.
//!
//!     nextlayer-cef-page --selftest --url http://127.0.0.1:18080/a.html \
//!         --then http://127.0.0.1:18080/b.html --out /tmp/page-b.ppm
//!
//! No URL is compiled in: the printer's address is not a fact about this repository.

use nextlayer_page::{PANEL, PageSurface, shutdown};
use std::time::{Duration, Instant};

fn main() {
    // Chromium runs its renderer, GPU and utility processes by re-executing this program with
    // --type=..., so execute_process has to be the first thing that happens here: before argument
    // parsing, before the engine is initialised, before anything of ours runs at all.
    let main_args = cef::args::Args::new();
    let exit_code =
        cef::execute_process(Some(main_args.as_main_args()), None, std::ptr::null_mut());
    if exit_code >= 0 {
        std::process::exit(exit_code);
    }

    let args = parse_args();
    if args.url.is_empty() || args.out.is_empty() {
        eprintln!("usage: nextlayer-cef-page --url URL --out PATH [--size WxH] [--seconds N]");
        std::process::exit(2);
    }

    if args.selftest {
        let code = run_selftest(&args);
        // The surface's Drop closed the browser; only then may the engine be shut down.
        shutdown();
        std::process::exit(code);
    }

    let mut page = match PageSurface::open_with(args.url.clone(), args.size, args.accelerated) {
        Ok(page) => page,
        Err(why) => {
            eprintln!("nextlayer-cef-page: {why}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "nextlayer-cef-page: {} at {}x{}, watching for {} s",
        page.url(),
        args.size.0,
        args.size.1,
        args.seconds
    );

    // The engine pumps its own message loop (CEF's browser-process UI thread), so there is nothing
    // to call here: this only waits, and takes whatever frame arrived.
    // A press, once the page has had a moment to lay out: the point is in page pixels, the same
    // space a click from the control socket uses.
    if let Some((x, y)) = args.click {
        std::thread::sleep(Duration::from_millis(1500));
        page.click(x, y);
        eprintln!("nextlayer-cef-page: pressed {x},{y}");
    }

    let deadline = Instant::now() + Duration::from_secs_f64(args.seconds);
    let mut frame = None;
    let mut paints = 0u64;
    while Instant::now() < deadline {
        if let Some(next) = page.take_frame() {
            paints += 1;
            frame = Some(next);
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let (popup_rect, popup_visible, popup_frames) = page.popup();
    let where_ = popup_rect.map_or_else(
        || "nowhere".to_owned(),
        |rect| format!("{},{} {}x{}", rect.x, rect.y, rect.width, rect.height),
    );
    eprintln!(
        "nextlayer-cef-page: popup {}, {} frame(s), at {}",
        if popup_visible { "showing" } else { "hidden" },
        popup_frames,
        where_
    );
    let accelerated = page.accelerated_frames();
    eprintln!(
        "nextlayer-cef-page: accelerated {} frame(s), first: {}",
        accelerated.count,
        accelerated
            .shape
            .clone()
            .unwrap_or_else(|| "none".to_owned())
    );

    let status = page.status();
    eprintln!(
        "nextlayer-cef-page: load {} — {}",
        if status.loading {
            "still loading".to_string()
        } else {
            match status.http {
                Some(http) => format!("ended, http {http}"),
                None => "never ended".to_string(),
            }
        },
        status
            .error
            .clone()
            .unwrap_or_else(|| "no error".to_string())
    );

    let Some(frame) = frame else {
        eprintln!("nextlayer-cef-page: nothing was painted; no PPM written");
        drop_page(page);
        return;
    };
    let (lit, mean) = summary(&frame);
    eprintln!(
        "nextlayer-cef-page: {} frame(s), {}x{} px, lit {:.1} %, mean rgb {:.1}/{:.1}/{:.1}",
        paints,
        frame.size.0,
        frame.size.1,
        lit * 100.0,
        mean[0],
        mean[1],
        mean[2]
    );

    let ppm = ppm(&frame);
    match std::fs::write(&args.out, &ppm) {
        Ok(()) => eprintln!(
            "nextlayer-cef-page: wrote {} ({} bytes)",
            args.out,
            ppm.len()
        ),
        Err(err) => eprintln!("nextlayer-cef-page: could not write {}: {err}", args.out),
    }
    drop_page(page);
}

/// Close the page before shutting the engine down: CEF cannot be shut down while a browser exists.
fn drop_page(page: PageSurface) {
    drop(page);
    shutdown();
}

/// The share of pixels that are not pure black, and the mean channel value. A page that never
/// painted and a page that painted white are both "no error" to CEF, so the probe answers with a
/// number instead of an exit code.
fn summary(frame: &nextlayer_page::PageFrame) -> (f64, [f64; 3]) {
    let pixels = frame.bgra.len() / 4;
    if pixels == 0 {
        return (0.0, [0.0; 3]);
    }
    let mut lit = 0usize;
    let mut sum = [0u64; 3];
    for [b, g, r, _] in frame.bgra.as_chunks::<4>().0.iter().copied() {
        if r != 0 || g != 0 || b != 0 {
            lit += 1;
        }
        sum[0] += r as u64;
        sum[1] += g as u64;
        sum[2] += b as u64;
    }
    let n = pixels as f64;
    (
        lit as f64 / n,
        [sum[0] as f64 / n, sum[1] as f64 / n, sum[2] as f64 / n],
    )
}

/// A binary PPM (P6): colour, 8 bits per channel, top-down — the order Chromium paints in.
fn ppm(frame: &nextlayer_page::PageFrame) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame.bgra.len() / 4 * 3 + 32);
    out.extend_from_slice(format!("P6\n{} {}\n255\n", frame.size.0, frame.size.1).as_bytes());
    for [b, g, r, _] in frame.bgra.as_chunks::<4>().0.iter().copied() {
        out.extend_from_slice(&[r, g, b]);
    }
    out
}

struct Args {
    url: String,
    /// The second address `--selftest` navigates to; the check is that the picture changes.
    then: Option<String>,
    out: String,
    size: (u32, u32),
    seconds: f64,
    /// Run the surface's verbs against the real browser instead of just watching a frame arrive.
    selftest: bool,
    /// Ask the engine for GPU frames (a DMA-BUF on Linux) instead of pixels.
    accelerated: bool,
    /// A point to press after the page has loaded, for checking that a popup opens and answers.
    click: Option<(f32, f32)>,
}

fn parse_args() -> Args {
    let mut args = Args {
        url: String::new(),
        then: None,
        out: String::new(),
        size: PANEL,
        seconds: 10.0,
        selftest: false,
        accelerated: false,
        click: None,
    };
    let raw = std::env::args().skip(1).collect::<Vec<_>>();
    let mut i = 0;
    while i < raw.len() {
        let flag = raw[i].as_str();
        let value = raw.get(i + 1).cloned();
        match (flag, value) {
            ("--url", Some(v)) => {
                args.url = v;
                i += 2;
            }
            ("--out", Some(v)) => {
                args.out = v;
                i += 2;
            }
            ("--selftest", _) => {
                args.selftest = true;
                i += 1;
            }
            ("--accelerated", _) => {
                args.accelerated = true;
                i += 1;
            }
            ("--click", Some(v)) => {
                if let Some((x, y)) = v.split_once(',')
                    && let (Ok(x), Ok(y)) = (x.trim().parse(), y.trim().parse())
                {
                    args.click = Some((x, y));
                }
                i += 2;
            }
            ("--then", Some(v)) => {
                args.then = Some(v);
                i += 2;
            }
            ("--seconds", Some(v)) => {
                args.seconds = v.parse().unwrap_or(args.seconds);
                i += 2;
            }
            ("--size", Some(v)) => {
                if let Some((w, h)) = v.split_once('x')
                    && let (Ok(w), Ok(h)) = (w.parse(), h.parse())
                {
                    args.size = (w, h);
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    args
}

/// The surface's verbs, against the real browser, with a verdict per line.
///
/// A library that compiles is not a library that works: `open` can be right while `resize` never
/// reaches Chromium, `navigate` can silently do nothing because the browser handle is not there
/// yet, and `reload` can be a no-op nobody notices. So each verb is checked by its *effect*: a frame
/// of the new size, a frame whose pixels changed, a load that ends without an error.
fn run_selftest(args: &Args) -> i32 {
    let mut report = Report::default();
    // What a reload will be compared against, once there is something to compare.
    let mut reloaded_from: Option<nextlayer_page::PageFrame> = None;

    let mut page = match PageSurface::open(args.url.clone(), args.size) {
        Ok(page) => page,
        Err(why) => {
            println!("FAIL open — {why}");
            return 1;
        }
    };

    // 1. It renders, at the size it was asked for.
    let started = Instant::now();
    let frame = match wait_for_frame(&mut page, Duration::from_secs(20)) {
        Ok(frame) => frame,
        Err(why) => {
            println!("FAIL open — painted nothing: {why}");
            return 1;
        }
    };
    report.check(
        frame.size == args.size,
        &format!(
            "open — {}x{} painted after {} ms",
            frame.size.0,
            frame.size.1,
            started.elapsed().as_millis()
        ),
    );

    // 2. Resizing reaches the browser: the frame comes back at the new size, not a scaled copy of the
    //    old one.
    let smaller = (1000, 600);
    page.resize(smaller);
    let resized = match wait_for_size(&mut page, smaller, Duration::from_secs(10)) {
        Ok(frame) => {
            report.check(
                frame.size == smaller,
                &format!("resize — repainted at {}x{}", frame.size.0, frame.size.1),
            );
            frame
        }
        Err(why) => {
            report.check(false, &format!("resize — {why}"));
            frame
        }
    };

    // 3. Navigating loads the second address, and the picture is a different picture *of the same
    //    size*: comparing against the pre-resize frame would pass on the size alone and prove
    //    nothing about the navigation.
    let before = resized.bgra.clone();
    if let Some(then) = &args.then {
        page.navigate(then.clone());
        let settled = wait_for_settle(&page, Duration::from_secs(20));
        report.check(
            settled.error.is_none() && settled.http.is_some(),
            &format!(
                "navigate — http {:?}, {}",
                settled.http,
                settled.error.clone().unwrap_or_else(|| "no error".into())
            ),
        );
        match wait_for_frame(&mut page, Duration::from_secs(20)) {
            Ok(after) => {
                report.check(
                    after.size == resized.size && after.bgra != before,
                    &format!(
                        "navigate — the picture changed at {}x{}: {}",
                        after.size.0,
                        after.size.1,
                        describe(&resized, &after)
                    ),
                );
                reloaded_from = Some(after.clone());
                if !args.out.is_empty() {
                    let written = ppm(&after);
                    if std::fs::write(&args.out, &written).is_ok() {
                        println!(
                            "     the navigated frame was written to {} ({} bytes)",
                            args.out,
                            written.len()
                        );
                    }
                }
            }
            Err(why) => report.check(false, &format!("navigate — no frame afterwards: {why}")),
        }
    } else {
        println!("skip navigate — no --then address was given");
    }

    // 4. Reloading does not leave the page broken. It may paint nothing (the bytes are already what
    //    is on screen, and Chromium is entitled to say so), so the check is the load's own state.
    let repainted_from = reloaded_from.clone();
    page.reload();
    let reloaded = wait_for_settle(&page, Duration::from_secs(20));
    report.check(
        reloaded.error.is_none() && !reloaded.loading,
        &format!(
            "reload — settled (http {:?}, {})",
            reloaded.http,
            reloaded.error.clone().unwrap_or_else(|| "no error".into())
        ),
    );
    // A reload that is really a second request changes the picture when the server answers with
    // something new (the fixture's /tick.html does). Against byte-identical content Chromium may
    // paint nothing at all, so "no repaint" is reported rather than failed.
    match (
        repainted_from,
        wait_for_frame(&mut page, Duration::from_secs(5)),
    ) {
        (Some(before), Ok(after)) => {
            println!("     reload — repainted: {}", describe(&before, &after))
        }
        (Some(_), Err(_)) => println!("     reload — no repaint within 5 s"),
        (None, _) => {}
    }

    // 5. A host that is not listening produces an error in the engine's own words, instead of a
    //    blank screen and silence.
    // A port Chromium will happily connect to (port 1 is refused as an unsafe port, which would be
    // testing a different rule) and that nothing is listening on.
    let dead = "http://127.0.0.1:18099/";
    page.navigate(dead);
    let failed = wait_for_error(&page, Duration::from_secs(20));
    // The error has to be *this* address's: any failure would pass a weaker check, and a cancelled
    // previous load is exactly the kind of thing that turns a red light green.
    let names_the_host = failed.as_deref().is_some_and(|why| why.contains(dead));
    report.check(
        names_the_host,
        &format!(
            "error — {}",
            failed
                .clone()
                .unwrap_or_else(|| format!("{dead} reported nothing at all"))
        ),
    );

    println!("\n{} check(s) failed", report.failures);
    drop(page);
    i32::from(report.failures > 0)
}

#[derive(Default)]
struct Report {
    failures: usize,
}

impl Report {
    fn check(&mut self, ok: bool, line: &str) {
        println!("{} {line}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            self.failures += 1;
        }
    }
}

/// Wait for the next frame, whatever size it is.
fn wait_for_frame(
    page: &mut PageSurface,
    timeout: Duration,
) -> Result<nextlayer_page::PageFrame, String> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(frame) = page.take_frame() {
            return Ok(frame);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(format!("no frame within {:.0} s", timeout.as_secs_f32()))
}

/// Wait for a frame at exactly this size. A paint of the old size can still arrive after a resize,
/// so this keeps looking rather than taking the first thing it sees.
fn wait_for_size(
    page: &mut PageSurface,
    size: (u32, u32),
    timeout: Duration,
) -> Result<nextlayer_page::PageFrame, String> {
    let deadline = Instant::now() + timeout;
    let mut last = None;
    while Instant::now() < deadline {
        if let Some(frame) = page.take_frame() {
            if frame.size == size {
                return Ok(frame);
            }
            last = Some(frame.size);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(match last {
        Some((width, height)) => format!(
            "still painting {width}x{height} {:.0} s after a resize to {}x{}",
            timeout.as_secs_f32(),
            size.0,
            size.1
        ),
        None => format!("nothing painted in {:.0} s", timeout.as_secs_f32()),
    })
}

/// Wait until the page is neither loading nor failed, and answer what it said.
fn wait_for_settle(page: &PageSurface, timeout: Duration) -> nextlayer_page::PageStatus {
    let deadline = Instant::now() + timeout;
    loop {
        let status = page.status();
        if !status.loading || status.error.is_some() || Instant::now() >= deadline {
            return status;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Wait until the load reports a failure, if it ever does.
fn wait_for_error(page: &PageSurface, timeout: Duration) -> Option<String> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(why) = page.status().error {
            return Some(why);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// One line describing how two frames differ, in numbers rather than in adjectives.
fn describe(before: &nextlayer_page::PageFrame, after: &nextlayer_page::PageFrame) -> String {
    let (before_lit, before_mean) = summary(before);
    let (after_lit, after_mean) = summary(after);
    format!(
        "lit {:.1} % → {:.1} %, mean rgb {:.0}/{:.0}/{:.0} → {:.0}/{:.0}/{:.0}",
        before_lit * 100.0,
        after_lit * 100.0,
        before_mean[0],
        before_mean[1],
        before_mean[2],
        after_mean[0],
        after_mean[1],
        after_mean[2]
    )
}
