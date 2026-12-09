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

    let mut page = match PageSurface::open(args.url.clone(), args.size) {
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
    out: String,
    size: (u32, u32),
    seconds: f64,
}

fn parse_args() -> Args {
    let mut args = Args {
        url: String::new(),
        out: String::new(),
        size: PANEL,
        seconds: 10.0,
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
